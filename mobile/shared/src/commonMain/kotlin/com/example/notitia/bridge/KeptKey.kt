package com.example.notitia.bridge

private const val ACCOUNT = "meetings-key"

// Where a system keeps a secret for the app, under an account name: the Keychain of the iPhone, and a stand-in for the
// tests. Every function throws KeyVaultException when the system does not answer.
interface KeyVault {
    fun read(account: String): ByteArray?

    fun write(account: String, secret: ByteArray)

    // From the system's own source of randomness.
    fun random(bytes: Int): ByteArray
}

class KeyVaultException : Exception()

// The key of the app where the system keeps the key itself, as on the computer (docs/adr/0007-cle-de-l-app.md, its twin
// in desktop/host/src/keystore.rs): 32 bytes drawn once. null when there is none now: the app then records nothing, and
// asks again at its next launch, for a vault that does not answer must never cost the key.
fun keptKey(vault: KeyVault, nowMs: Long): ByteArray? = try {
    val kept = vault.read(ACCOUNT)
    when {
        kept == null -> vault.drawn()
        kept.size == KEY_BYTES -> kept
        // It will never be a key: set aside, never lost, before a new one takes its place.
        else -> {
            vault.keep("$ACCOUNT.lost-$nowMs", kept)
            vault.drawn()
        }
    }
} catch (_: KeyVaultException) {
    null
}

private fun KeyVault.drawn(): ByteArray = random(KEY_BYTES).also { keep(ACCOUNT, it) }

// Read back before anything relies on it: a key the vault lost would seal what nobody could open again.
private fun KeyVault.keep(account: String, secret: ByteArray) {
    write(account, secret)
    if (read(account)?.contentEquals(secret) != true) throw KeyVaultException()
}

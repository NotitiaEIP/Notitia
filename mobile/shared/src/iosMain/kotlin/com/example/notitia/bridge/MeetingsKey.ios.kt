package com.example.notitia.bridge

import kotlin.time.Clock
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.convert
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFDictionaryRef
import platform.CoreFoundation.CFDictionarySetValue
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFStringRef
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFBooleanTrue
import platform.CoreFoundation.kCFTypeDictionaryKeyCallBacks
import platform.CoreFoundation.kCFTypeDictionaryValueCallBacks
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.Security.SecItemAdd
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemUpdate
import platform.Security.SecRandomCopyBytes
import platform.Security.errSecItemNotFound
import platform.Security.errSecSuccess
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrAccount
import platform.Security.kSecAttrService
import platform.Security.kSecClass
import platform.Security.kSecClassGenericPassword
import platform.Security.kSecRandomDefault
import platform.Security.kSecReturnData
import platform.Security.kSecValueData

private const val SERVICE = "notitia-meetings"

// The key of the app, which the core seals the meetings with: null when the Keychain gives none now.
fun meetingsKey(): ByteArray? = keptKey(Keychain, Clock.System.now().toEpochMilliseconds())

// Kept on this iPhone alone, out of iCloud and of every backup (product rule 3). Readable with the screen locked once
// the iPhone was unlocked after it started: a meeting goes on recording locked (US-12).
@OptIn(ExperimentalForeignApi::class)
private object Keychain : KeyVault {
    override fun read(account: String): ByteArray? = memScoped {
        val found = alloc<CFTypeRefVar>()
        val status = asking(entry(account) + (kSecReturnData to kCFBooleanTrue)) { SecItemCopyMatching(it, found.ptr) }
        when (status) {
            errSecSuccess -> bytes(CFBridgingRelease(found.value) as? NSData ?: throw KeyVaultException())
            errSecItemNotFound -> null
            else -> throw KeyVaultException()
        }
    }

    override fun write(account: String, secret: ByteArray) {
        val kept = mapOf(
            kSecValueData to data(secret),
            kSecAttrAccessible to kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        )
        var status = asking(entry(account)) { entry -> asking(kept) { SecItemUpdate(entry, it) } }
        if (status == errSecItemNotFound) status = asking(entry(account) + kept) { SecItemAdd(it, null) }
        if (status != errSecSuccess) throw KeyVaultException()
    }

    override fun random(bytes: Int): ByteArray = ByteArray(bytes).also { drawn ->
        val status = drawn.usePinned { SecRandomCopyBytes(kSecRandomDefault, bytes.convert(), it.addressOf(0)) }
        if (status != errSecSuccess) throw KeyVaultException()
    }

    private fun entry(account: String): Map<CFStringRef?, Any?> = mapOf(
        kSecClass to kSecClassGenericPassword,
        kSecAttrService to SERVICE,
        kSecAttrAccount to account,
    )

    // The Keychain takes Core Foundation values: its own constants as they are, a text or bytes bridged. The dictionary
    // holds them until it is let go.
    private fun <T> asking(terms: Map<CFStringRef?, Any?>, ask: (CFDictionaryRef?) -> T): T {
        val query = CFDictionaryCreateMutable(
            null, 0, kCFTypeDictionaryKeyCallBacks.ptr, kCFTypeDictionaryValueCallBacks.ptr,
        )
        try {
            terms.forEach { (name, term) ->
                if (term is CPointer<*>) {
                    CFDictionarySetValue(query, name, term)
                } else {
                    val bridged = CFBridgingRetain(term)
                    CFDictionarySetValue(query, name, bridged)
                    CFRelease(bridged)
                }
            }
            return ask(query)
        } finally {
            CFRelease(query)
        }
    }
}

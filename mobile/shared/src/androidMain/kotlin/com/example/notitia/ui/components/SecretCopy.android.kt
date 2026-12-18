package com.example.notitia.ui.components

import android.content.ClipData
import android.content.ClipboardManager
import android.os.PersistableBundle
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.getSystemService

// ClipDescription.EXTRA_IS_SENSITIVE from Android 13, which keyboards read before it too.
private const val EXTRA_IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"

@Composable
actual fun rememberSecretCopy(): (text: String) -> Unit {
    val context = LocalContext.current
    return remember(context) {
        { text ->
            val clip = ClipData.newPlainText(null, text)
            clip.description.extras = PersistableBundle().apply { putBoolean(EXTRA_IS_SENSITIVE, true) }
            context.getSystemService<ClipboardManager>()?.setPrimaryClip(clip)
        }
    }
}

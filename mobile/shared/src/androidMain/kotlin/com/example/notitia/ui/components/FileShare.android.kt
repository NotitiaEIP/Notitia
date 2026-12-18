package com.example.notitia.ui.components

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import com.example.notitia.bridge.FILE_PROVIDER
import java.io.File

// Any type the other app takes: WhatsApp, Quick Share or a cable keep the bytes as they are, and the phone that opens the
// file knows it by what the core reads in it, not by its type.
@Composable
actual fun rememberFileShare(): (path: String) -> Unit {
    val context = LocalContext.current
    return remember(context) {
        { path ->
            val file = FileProvider.getUriForFile(context, "${context.packageName}$FILE_PROVIDER", File(path))
            val send = Intent(Intent.ACTION_SEND)
                .setType("application/octet-stream")
                .putExtra(Intent.EXTRA_STREAM, file)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            // Through the clip, the chooser may read the file to preview it, and the app chosen to send it.
            send.clipData = ClipData.newRawUri(null, file)
            val chooser = Intent.createChooser(send, null)
            if (context !is Activity) chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(chooser)
        }
    }
}

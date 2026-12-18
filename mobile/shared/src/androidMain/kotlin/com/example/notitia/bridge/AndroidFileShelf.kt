package com.example.notitia.bridge

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import com.example.notitia.meeting.ReceivedFile
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

// Appended to the app's id: the authority of the FileProvider of the manifest, which shares the folder of the files
// sent and nothing else (res/xml/file_paths.xml).
const val FILE_PROVIDER = ".files"

// In the app's cache, which no backup takes.
class AndroidFileShelf(private val context: Context) : FileShelf {
    override val sent: String = File(context.cacheDir, "sent").path

    override val received: String = File(context.cacheDir, "received").path

    // The address is the content:// of the app that holds the file, which lent it to this one with the intent.
    override fun copy(address: String, path: String, limit: Long): Boolean = try {
        val input = context.contentResolver.openInputStream(address.toUri())
        input?.use { from -> File(path).outputStream().use { to -> copied(from, to, limit) } } == true
    } catch (_: IOException) {
        false
    } catch (_: SecurityException) {
        false
    }
}

// A file opened with Notitia, or shared to it: null for any other intent.
fun receivedFile(intent: Intent): ReceivedFile? {
    val address = when (intent.action) {
        Intent.ACTION_VIEW -> intent.data
        Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
        else -> null
    }
    return address?.let { ReceivedFile(it.toString()) }
}

private fun copied(from: InputStream, to: OutputStream, limit: Long): Boolean {
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    var total = 0L
    while (true) {
        val read = from.read(buffer)
        if (read < 0) return true
        total += read
        if (total > limit) return false
        to.write(buffer, 0, read)
    }
}

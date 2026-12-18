package com.example.notitia.bridge

import com.example.notitia.meeting.FileOpening
import com.example.notitia.meeting.FileProblem
import com.example.notitia.meeting.FileWriting
import com.example.notitia.meeting.MeetingFiles
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.io.IOException
import kotlinx.io.files.FileSystem
import kotlinx.io.files.Path
import kotlinx.io.files.SystemFileSystem

// Where this device keeps the files of meetings it sends and receives: its cache, out of every backup (product rule 3),
// which the system may empty while the app is closed. Each folder holds one file at most.
interface FileShelf {
    val sent: String
    val received: String

    // Copies to path the file another app hands this one, by its address there. Blocks for as long. false when it cannot
    // be read, or past limit bytes: no meeting weighs that much, and a film opened with Notitia by mistake must not
    // fill the phone.
    fun copy(address: String, path: String, limit: Long): Boolean
}

// Hours of audio at 24 kb/s weigh tens of MiB.
private const val RECEIVED_LIMIT = 1L shl 30

private const val RECEIVED_NAME = "received.notitia"

// A meeting sent as a file and a file received, by the core (docs/adr/0020-lien-entre-appareils.md, rule 40): this only
// keeps the files where the platform said, and tells how each ended as the screens read it. The key of a file is drawn
// in the first turn of its connection, on the connections' threads: never on the calls', which it would hold up.
internal class CoreFiles(
    private val session: CoreSession,
    // null where this app cannot share a file yet.
    private val shelf: FileShelf?,
    // As the app it goes through shows it, in clear: never the meeting's title nor its date (product rule 1).
    private val name: suspend () -> String,
    scope: CoroutineScope,
    private val files: FileSystem = SystemFileSystem,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : MeetingFiles {
    override val canSend = shelf != null

    // The file sent last was shared long ago.
    init {
        shelf?.let { scope.launch(io) { emptied(Path(it.sent)) } }
    }

    override suspend fun write(meeting: String): FileWriting {
        val shelf = shelf ?: return FileWriting.Failed
        val code = session.drawCode() ?: return FileWriting.Failed
        val path = Path(shelf.sent, name())
        val file = withContext(io) { if (emptied(Path(shelf.sent))) FileSocket.writing(path, files) else null }
        val end = file?.let { session.exportFile(meeting, code, it) }?.let(::readFileEnd)
        if (end is FileEnd.Written) return FileWriting.Written(path.toString(), code, audio = end.audios > 0)
        withContext(io) { erase(path) }
        return if (end == FileEnd.Refused(FileEnd.Why.Absent)) FileWriting.Unavailable else FileWriting.Failed
    }

    override suspend fun receive(address: String): String? {
        val shelf = shelf ?: return null
        return withContext(io) {
            val path = Path(shelf.received, RECEIVED_NAME)
            if (emptied(Path(shelf.received)) && shelf.copy(address, path.toString(), RECEIVED_LIMIT)) {
                path.toString()
            } else {
                erase(path)
                null
            }
        }
    }

    // A text that is no code is told as a wrong one, and so is a core that is not open: nothing of the app works then.
    override suspend fun open(path: String, code: String): FileOpening {
        val file = withContext(io) { FileSocket.reading(Path(path), files) } ?: return FileOpening.Refused(FileProblem.Damaged)
        val end = session.importFile(code, file) ?: return FileOpening.Refused(FileProblem.WrongCode)
        return when (val read = readFileEnd(end)) {
            is FileEnd.Imported -> read.opening()
            is FileEnd.Refused -> FileOpening.Refused(read.why.problem())
            else -> FileOpening.Refused(FileProblem.Failed)
        }
    }

    override suspend fun forget(path: String) = withContext(io) { erase(Path(path)) }

    // The folder made, its file erased. false when the disk refuses.
    private fun emptied(folder: Path): Boolean = try {
        if (files.exists(folder)) files.list(folder).forEach(::erase) else files.createDirectories(folder)
        true
    } catch (_: IOException) {
        false
    }

    private fun erase(path: Path) {
        try {
            files.delete(path, mustExist = false)
        } catch (_: IOException) {
        }
    }
}

// The apps send one meeting per file: a file of none is none of theirs.
private fun FileEnd.Imported.opening(): FileOpening = meetings.firstOrNull()?.let(FileOpening::Opened)
    ?: if (deleted.isNotEmpty()) FileOpening.DeletedHere else FileOpening.Refused(FileProblem.Damaged)

private fun FileEnd.Why.problem(): FileProblem = when (this) {
    FileEnd.Why.Code -> FileProblem.WrongCode
    FileEnd.Why.Foreign -> FileProblem.NotAMeeting
    FileEnd.Why.Newer -> FileProblem.ThisAppOutdated
    FileEnd.Why.Broken -> FileProblem.Damaged
    FileEnd.Why.Locked, FileEnd.Why.Absent -> FileProblem.Failed
}

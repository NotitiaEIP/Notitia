package com.example.notitia.bridge

import com.example.notitia.meeting.FileOpening
import com.example.notitia.meeting.FileProblem
import com.example.notitia.meeting.FileWriting
import com.example.notitia.meeting.RecorderState
import com.example.notitia.recording.audio
import java.io.File
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

// Two real cores never linked, each in a folder of its own: a meeting recorded on one opens on the other by a file,
// through the session, the loop of the app and a file in place of a socket. What no fake can prove: that the file the
// core writes turn by turn is whole on the disk, and read back as it was written.
class RustFileTest {
    private val folder = createTempDirectory("rust-file").toFile()

    @AfterTest
    fun clear() {
        folder.deleteRecursively()
    }

    // Its cache in the test's folder. A file received is copied from a path, as Android copies it from a content://.
    private class Shelf(root: File) : FileShelf {
        override val sent = File(root, "sent").path

        override val received = File(root, "received").path

        override fun copy(address: String, path: String, limit: Long): Boolean {
            val from = File(address)
            if (!from.isFile || from.length() > limit) return false
            from.copyTo(File(path), overwrite = true)
            return true
        }
    }

    private class Device(val session: CoreSession, val files: CoreFiles, val cache: File)

    private fun device(name: String, key: Byte): Device {
        val session = CoreSession(RustCore(), File(folder, name).path, key = { ByteArray(KEY_BYTES) { key } })
        val cache = File(folder, "$name-cache")
        val files = CoreFiles(session, Shelf(cache), name = { "Réunion Notitia.notitia" }, scope = CoroutineScope(Dispatchers.IO))
        return Device(session, files, cache)
    }

    // Two seconds said, then stopped. No engine hears it here: its transcription stays owed, to this device alone.
    private suspend fun recorded(device: Device): String = withTimeout(30.seconds) {
        val session = device.session
        session.meetings.first { it != null }
        session.send(Command.Start(tracks = 1, offsetMinutes = 60))
        session.recorder.first { it is RecorderState.Recording }
        session.hear(audio(2_000))
        session.send(Command.Stop)
        session.recorder.first { it == RecorderState.Idle }
        checkNotNull(session.meetings.map { it?.singleOrNull()?.id }.first { it != null })
    }

    private suspend fun Device.holds(meeting: String): Boolean =
        withTimeout(10.seconds) { session.meetings.first { it != null } }.orEmpty().any { it.id == meeting }

    // One character changed: no other code opens the file.
    private fun wrong(code: String) = (if (code[0] == 'A') "B" else "A") + code.drop(1)

    @Test
    fun aMeetingRecordedOnOneDeviceOpensOnAnotherThatWasNeverLinked() = runBlocking {
        val (phone, colleague) = device("phone", 1) to device("colleague", 2)
        val meeting = recorded(phone)
        val written = assertIs<FileWriting.Written>(phone.files.write(meeting))
        assertTrue(written.audio)
        assertEquals("Réunion Notitia.notitia", File(written.path).name)
        val received = assertNotNull(colleague.files.receive(written.path))
        assertEquals(FileOpening.Refused(FileProblem.WrongCode), colleague.files.open(received, wrong(written.code)))
        assertFalse(colleague.holds(meeting), "a wrong code writes nothing")
        // As the user may type it: in small letters, a space in place of the dash.
        val typed = written.code.lowercase().replace('-', ' ')
        assertEquals(FileOpening.Opened(meeting), colleague.files.open(received, typed))
        val kept = withTimeout(10.seconds) { colleague.session.meetings.map { it?.firstOrNull { it.id == meeting } }.first { it != null } }
        val sent = assertNotNull(phone.session.meeting(meeting))
        assertEquals(sent.startedAt to sent.duration, kept?.startedAt to kept?.duration)
        assertEquals(FileOpening.Opened(meeting), colleague.files.open(received, written.code), "a file read again changes nothing")
        colleague.files.forget(received)
        assertFalse(File(received).exists())
    }

    // Deleted here, it leaves a trace, which a file does not overrule (docs/adr/0020-lien-entre-appareils.md, rule 14).
    @Test
    fun aMeetingDeletedHereIsToldSoAndNotBroughtBack() = runBlocking {
        val (phone, colleague) = device("phone", 1) to device("colleague", 2)
        val meeting = recorded(phone)
        val written = assertIs<FileWriting.Written>(phone.files.write(meeting))
        val received = assertNotNull(colleague.files.receive(written.path))
        assertEquals(FileOpening.Opened(meeting), colleague.files.open(received, written.code))
        colleague.session.send(Change.Delete(setOf(meeting)))
        withTimeout(10.seconds) { colleague.session.meetings.first { list -> list?.none { it.id == meeting } == true } }
        assertEquals(FileOpening.DeletedHere, colleague.files.open(received, written.code))
        assertFalse(colleague.holds(meeting))
    }

    @Test
    fun aFileThatIsNoMeetingSentOrIsCutIsToldSoAndOnlyTheLastFileSentIsKept() = runBlocking {
        val (phone, colleague) = device("phone", 1) to device("colleague", 2)
        val meeting = recorded(phone)
        val written = assertIs<FileWriting.Written>(phone.files.write(meeting))
        // A meeting as the app stores it shares the extension of a file sent.
        val stored = File(folder, "phone/$meeting.notitia")
        assertTrue(stored.isFile)
        val opened = { file: File -> runBlocking { colleague.files.open(assertNotNull(colleague.files.receive(file.path)), written.code) } }
        assertEquals(FileOpening.Refused(FileProblem.NotAMeeting), opened(stored))
        val bytes = File(written.path).readBytes()
        val cut = File(folder, "cut.notitia").apply { writeBytes(bytes.copyOf(bytes.size / 2)) }
        assertEquals(FileOpening.Refused(FileProblem.Damaged), opened(cut))
        assertFalse(colleague.holds(meeting))
        assertNull(colleague.files.receive(File(folder, "gone.notitia").path))
        assertEquals(emptyList(), File(colleague.cache, "received").list().orEmpty().toList())
        // A new file for the same meeting: a new code, and the first file erased.
        val again = assertIs<FileWriting.Written>(phone.files.write(meeting))
        assertNotEquals(written.code, again.code)
        assertEquals(listOf("Réunion Notitia.notitia"), File(phone.cache, "sent").list().orEmpty().toList())
        assertEquals(FileWriting.Unavailable, phone.files.write("recorded-9"))
        assertEquals(FileWriting.Failed, phone.files.write("../recorded-9"))
    }
}

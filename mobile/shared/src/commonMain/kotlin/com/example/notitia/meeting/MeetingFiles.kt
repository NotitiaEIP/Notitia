package com.example.notitia.meeting

// A meeting sent to another device as a file, and a file received opened (docs/adr/0020-lien-entre-appareils.md, rule
// 40): a colleague's phone, or the user's computer when the Wi-Fi keeps the two apart. The file holds the meeting and its
// audio, sealed under a code the user gives apart from it, never with it.
interface MeetingFiles {
    // false where this app cannot write one yet: the iPhone, a preview.
    val canSend: Boolean

    // The file of a meeting under a code drawn for it, the file sent before erased. A few tenths of a second.
    suspend fun write(meeting: String): FileWriting

    // A file another app handed this one, by its address there: copied into the app, so a wrong code can be typed again
    // after the user went to read the right one. Its path, or null when it cannot be read.
    suspend fun receive(address: String): String?

    // The file received at path, opened with the code the user typed.
    suspend fun open(path: String, code: String): FileOpening

    // The file received at path is opened or given up: it is erased.
    suspend fun forget(path: String)
}

// A file another app handed this one, by its address there: a new one each time, the same file handed twice included.
class ReceivedFile(val address: String)

sealed interface FileWriting {
    // path: the file to share, named as the other app shows it. code: what the receiver types, as the user reads it out.
    // audio: false once the audio is erased, or kept past its days: the file holds the meeting without it.
    data class Written(val path: String, val code: String, val audio: Boolean) : FileWriting

    // The meeting cannot leave now: it is being recorded, or gone.
    data object Unavailable : FileWriting

    // Ours, never the user's: a fault of the core or of this app, or a disk full.
    data object Failed : FileWriting
}

sealed interface FileOpening {
    // This device holds the meeting now, as the file had it, or with what it had more.
    data class Opened(val meeting: String) : FileOpening

    // The user deleted it on this device: a file does not bring it back (rule 14).
    data object DeletedHere : FileOpening

    data class Refused(val problem: FileProblem) : FileOpening
}

// Why a file received did not open, as the user can act on it.
enum class FileProblem {
    // Not the code of this file: the sender reads it again.
    WrongCode,

    // Not a meeting sent by Notitia.
    NotAMeeting,

    // Sent by a newer app: update this one.
    ThisAppOutdated,

    // Damaged or incomplete: ask for it again.
    Damaged,

    // Ours, never the user's.
    Failed,
}

// Nothing is written nor opened in a preview.
object PreviewMeetingFiles : MeetingFiles {
    override val canSend = false

    override suspend fun write(meeting: String): FileWriting = FileWriting.Failed

    override suspend fun receive(address: String): String? = null

    override suspend fun open(path: String, code: String): FileOpening = FileOpening.Refused(FileProblem.Failed)

    override suspend fun forget(path: String) = Unit
}

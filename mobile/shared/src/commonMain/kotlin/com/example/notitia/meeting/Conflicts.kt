package com.example.notitia.meeting

// A value of a meeting that this device and another both wrote, of which one version was kept, as the core tells it.
// field is the value's own name ("title", "done"...), action the action it is of, kept and lost the two devices by their
// id in the marks, as LinkedDevice.device names them, and what the value whole, as the core knows it.
data class MeetingConflict(val what: String, val field: String, val action: String?, val kept: String, val lost: String)

// The conflicts the user has not read, by meeting, and this device as kept and lost name it: null until the core has
// told it.
data class UnreadConflicts(val device: String?, val byMeeting: Map<String, List<MeetingConflict>>) {
    operator fun get(meeting: String): List<MeetingConflict> = byMeeting[meeting].orEmpty()

    operator fun contains(meeting: String): Boolean = byMeeting[meeting].orEmpty().isNotEmpty()

    companion object {
        val None = UnreadConflicts(device = null, byMeeting = emptyMap())
    }
}

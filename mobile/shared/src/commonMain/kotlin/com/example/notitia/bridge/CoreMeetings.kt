package com.example.notitia.bridge

import com.example.notitia.meeting.Abilities
import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.Arrived
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingConflict
import com.example.notitia.meeting.Meetings
import com.example.notitia.meeting.Origin
import com.example.notitia.meeting.People
import com.example.notitia.meeting.TranscriptLine
import com.example.notitia.meeting.UnreadConflicts
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.datetime.LocalDate

// What the screens ask of the meetings, sent to the core as values. The list and the board are the session's, as the
// core tells them.
internal class CoreMeetings(private val session: CoreSession) : Meetings {
    override val meetings: StateFlow<List<Meeting>?> = session.meetings
    override val unsaved: StateFlow<Set<String>> = session.unsaved
    override val abilities: StateFlow<Abilities> = session.abilities
    override val board: StateFlow<ActionBoard?> = session.board
    override val lingering: StateFlow<Set<ActionId>> = session.lingering
    override val conflicts: StateFlow<UnreadConflicts> = session.conflicts
    override val unopened: StateFlow<Set<String>> = session.unopened
    override val fresh: StateFlow<Map<String, Origin>> = session.fresh
    override val arrivals: Flow<Arrived> = session.arrivals
    override val people: StateFlow<People?> = session.people

    override fun showBoard(today: LocalDate) = session.showBoard(today)

    override suspend fun transcript(id: String): List<TranscriptLine>? = session.meeting(id)?.transcript

    override fun rename(id: String, title: String) = edit(id, MeetingEdit.Rename(title))

    override fun delete(ids: Set<String>) = session.send(Change.Delete(ids))

    override fun rewrite(id: String) = session.send(Change.Rewrite(id))

    override fun setDone(id: ActionId, done: Boolean) = edit(id.meetingId, MeetingEdit.SetDone(id.actionId, done))

    override fun tick(id: ActionId, done: Boolean) = session.tick(id, done)

    override fun letGo(ids: Set<ActionId>) = session.letGo(ids)

    override fun setOwner(id: ActionId, owner: String?) = edit(id.meetingId, MeetingEdit.SetOwner(id.actionId, owner))

    override fun setDue(id: ActionId, due: LocalDate?) = session.setDue(id, due)

    override fun setReminder(id: ActionId, on: Boolean) = edit(id.meetingId, MeetingEdit.SetReminder(id.actionId, on))

    override fun dismissConflicts(meeting: String, shown: List<MeetingConflict>) =
        session.send(DismissConflicts(meeting, shown.map { Shown(it.what, it.kept, it.lost) }))

    override fun opened(meeting: String) = session.send(Opened(meeting))

    override fun seen(meetings: Set<String>) = session.seen(meetings)

    private fun edit(meeting: String, edit: MeetingEdit) = session.send(Change.Edit(meeting, edit))
}

package com.example.notitia.meeting

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.datetime.LocalDate

// What the screens ask of the meetings, which the Rust core holds: each change is a value, never a function, so it
// crosses the bridge.
interface Meetings {
    // null until the files are read, so the list never flashes empty at launch. Each meeting comes without its lines.
    val meetings: StateFlow<List<Meeting>?>

    // The meetings whose file is behind what the screens show, after a write that failed: a full disk, say. The core
    // writes them again with the next change.
    val unsaved: StateFlow<Set<String>>

    // What the engines of this device can do now: a meeting that owes more waits for a model.
    val abilities: StateFlow<Abilities>

    // Every action as the core places it on the day shown, with the meetings it was read in. null until it is there.
    val board: StateFlow<ActionBoard?>

    // Ticked on the board and not let go yet: they keep their place, so no card moves under the finger.
    val lingering: StateFlow<Set<ActionId>>

    // The values of meetings this device and another both wrote, one version kept, until the user has read them.
    val conflicts: StateFlow<UnreadConflicts>

    // The meetings that came from another device or a file and that the user has not opened here yet.
    val unopened: StateFlow<Set<String>>

    // The meetings arrived since the app started whose card the list has not shown yet, with where each came from:
    // their card glows once, when it first shows.
    val fresh: StateFlow<Map<String, Origin>>

    // Each meeting as it arrives, once: the user hears of those a sync brings together. Lost while nobody follows.
    val arrivals: Flow<Arrived>

    // Who is who, as the core colours people for every app. null until it is there.
    val people: StateFlow<People?>

    // The day of the screens: the board follows it, and each change of the actions.
    fun showBoard(today: LocalDate)

    // The lines of a meeting, read when they are shown. null when they cannot be read.
    suspend fun transcript(id: String): List<TranscriptLine>?

    fun rename(id: String, title: String)

    fun delete(ids: Set<String>)

    // Minutes that failed, or that an older app never wrote: owed again, to the core's writer.
    fun rewrite(id: String)

    fun setDone(id: ActionId, done: Boolean)

    // Ticked on the board: it keeps its place until it is let go.
    fun tick(id: ActionId, done: Boolean)

    fun letGo(ids: Set<ActionId>)

    fun setOwner(id: ActionId, owner: String?)

    // Within the days the board offers for it (ActionBoard.dueRange): the core refuses any other.
    fun setDue(id: ActionId, due: LocalDate?)

    fun setReminder(id: ActionId, on: Boolean)

    // The user read the conflicts of a meeting that were shown, on this device only: one noted since stays.
    fun dismissConflicts(meeting: String, shown: List<MeetingConflict>)

    // The user opened a meeting, on this device only: one that came from elsewhere is no longer unopened.
    fun opened(meeting: String)

    // The list showed the cards of these meetings: they glowed, and are fresh no more.
    fun seen(meetings: Set<String>)
}

// For previews, which have no core: the meetings, the board, the conflicts and the people they are given, which nothing
// changes.
class PreviewMeetings(
    shown: List<Meeting>,
    placed: ActionBoard? = null,
    unread: UnreadConflicts = UnreadConflicts.None,
    known: People = People.None,
) : Meetings {
    override val meetings: StateFlow<List<Meeting>?> = MutableStateFlow(shown)
    override val unsaved: StateFlow<Set<String>> = MutableStateFlow(emptySet())
    override val abilities: StateFlow<Abilities> = MutableStateFlow(Abilities(hear = true, write = true))
    override val board: StateFlow<ActionBoard?> = MutableStateFlow(placed)
    override val lingering: StateFlow<Set<ActionId>> = MutableStateFlow(emptySet())
    override val conflicts: StateFlow<UnreadConflicts> = MutableStateFlow(unread)
    override val unopened: StateFlow<Set<String>> = MutableStateFlow(emptySet())
    override val fresh: StateFlow<Map<String, Origin>> = MutableStateFlow(emptyMap())
    override val arrivals: Flow<Arrived> = emptyFlow()
    override val people: StateFlow<People?> = MutableStateFlow(known)

    override fun showBoard(today: LocalDate) = Unit

    override suspend fun transcript(id: String) = meetings.value?.firstOrNull { it.id == id }?.transcript

    override fun rename(id: String, title: String) = Unit

    override fun delete(ids: Set<String>) = Unit

    override fun rewrite(id: String) = Unit

    override fun setDone(id: ActionId, done: Boolean) = Unit

    override fun tick(id: ActionId, done: Boolean) = Unit

    override fun letGo(ids: Set<ActionId>) = Unit

    override fun setOwner(id: ActionId, owner: String?) = Unit

    override fun setDue(id: ActionId, due: LocalDate?) = Unit

    override fun setReminder(id: ActionId, on: Boolean) = Unit

    override fun dismissConflicts(meeting: String, shown: List<MeetingConflict>) = Unit

    override fun opened(meeting: String) = Unit

    override fun seen(meetings: Set<String>) = Unit
}

// As the core tells it in its engines event: a kind of work no engine can do waits for a model, and nothing is marked.
// ask: a question can be answered, which also takes the key of the app.
data class Abilities(val hear: Boolean, val write: Boolean, val ask: Boolean = false) {
    companion object {
        val None = Abilities(hear = false, write = false)
    }
}

package com.example.notitia.ui.actions

// The actions of one owner across every meeting, as the core places them (PlacedPerson), each with its text. key and
// name are null for the actions nobody owns. done and total feed the ring, open what the card unfolds on, late what
// the card says in red.
data class PersonActions(
    val key: String?,
    val name: String?,
    val open: List<TrackedAction>,
    val late: Int,
    val done: Int,
    val total: Int,
)

// While the list is on screen, the cards keep the order they first had, as the lists of Reminders: ticking the
// actions of one person one after the other must not send their card away under the next tap. Someone new comes in
// at the end, before the actions nobody owns. The order by late comes back the next time the list opens.
fun List<PersonActions>.keptInOrder(order: List<String?>): List<PersonActions> {
    val rank = order.withIndex().associate { (index, key) -> key to index }
    val (owned, unowned) = partition { it.key != null }
    val (known, new) = owned.partition { it.key in rank }
    return known.sortedBy { rank.getValue(it.key) } + new + unowned
}

package com.example.notitia.ui.meetings

import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import com.example.notitia.meeting.Arrived
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Origin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.arrival_from_another
import notitia.shared.generated.resources.arrival_from_device
import notitia.shared.generated.resources.arrival_from_file
import notitia.shared.generated.resources.arrival_open
import notitia.shared.generated.resources.arrival_received
import notitia.shared.generated.resources.arrival_received_elsewhere
import notitia.shared.generated.resources.arrival_show
import org.jetbrains.compose.resources.getPluralString
import org.jetbrains.compose.resources.getString
import org.jetbrains.compose.resources.stringResource

// A sync tells its meetings a few milliseconds apart: those told within this time are heard of together.
private const val BATCH_MS = 500L

// What the user hears of meetings a sync brought, beside the glow of their cards: never of a file, which the user has
// just opened. from is the device's name: null when it is no longer linked, or when several devices sent.
data class ArrivalNews(val meetings: List<String>, val from: String?)

fun arrivalNews(batch: List<Arrived>, devices: List<LinkedDevice>): ArrivalNews? {
    val sent = batch.filter { it.origin is Origin.Device }
    if (sent.isEmpty()) return null
    val key = (sent.map { it.origin }.distinct().singleOrNull() as? Origin.Device)?.key
    return ArrivalNews(sent.map { it.meeting }.distinct(), devices.firstOrNull { it.key == key }?.name)
}

// The line a card shows for a moment instead of its day, as it arrives.
@Composable
fun Origin.label(devices: List<LinkedDevice>): String = when (this) {
    is Origin.Device -> devices.firstOrNull { it.key == key }?.name
        ?.let { stringResource(Res.string.arrival_from_device, it) }
        ?: stringResource(Res.string.arrival_from_another)
    Origin.File -> stringResource(Res.string.arrival_from_file)
}

// One vibration for each sync, as Messages for a message come in, but never while recording: the microphone would hear
// it. The list shows what came glowing, so a message says it only when the list is not on screen, as WhatsApp does for
// another chat.
@Composable
fun FollowArrivals(
    arrivals: Flow<Arrived>,
    devices: () -> List<LinkedDevice>,
    listShown: Boolean,
    recording: Boolean,
    snackbars: SnackbarHostState,
    onOpen: (String) -> Unit,
    onShowList: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val shown by rememberUpdatedState(listShown)
    val quiet by rememberUpdatedState(recording)
    val open by rememberUpdatedState(onOpen)
    val showList by rememberUpdatedState(onShowList)
    LaunchedEffect(arrivals) {
        val batch = mutableListOf<Arrived>()
        // Each arrival starts the wait again; what came before it stays in the batch.
        arrivals.collectLatest { arrived ->
            batch += arrived
            delay(BATCH_MS)
            val news = arrivalNews(batch.toList(), devices())
            batch.clear()
            news ?: return@collectLatest
            if (!quiet) haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            if (shown) return@collectLatest
            // Apart, so the next sync does not cancel the message on screen.
            scope.launch {
                val count = news.meetings.size
                val message = news.from
                    ?.let { getPluralString(Res.plurals.arrival_received, count, count, it) }
                    ?: getPluralString(Res.plurals.arrival_received_elsewhere, count, count)
                val one = news.meetings.singleOrNull()
                val action = getString(if (one != null) Res.string.arrival_open else Res.string.arrival_show)
                val result = snackbars.showSnackbar(message, actionLabel = action, duration = SnackbarDuration.Short)
                if (result == SnackbarResult.ActionPerformed) one?.let(open) ?: showList()
            }
        }
    }
}

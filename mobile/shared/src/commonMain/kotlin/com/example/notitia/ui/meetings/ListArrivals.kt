package com.example.notitia.ui.meetings

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import com.example.notitia.ui.theme.NotitiaMotion
import com.example.notitia.ui.theme.NotitiaTheme
import com.example.notitia.ui.theme.reducedMotion
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.arrivals_waiting
import notitia.shared.generated.resources.arrow_upward
import org.jetbrains.compose.resources.painterResource
import org.jetbrains.compose.resources.pluralStringResource

private const val HALF_TURN = 180f

// The cards of the meetings arrived glow once each, the first time they are at least half on screen with the list in
// front of the user; then they are fresh no more. fresh and the result: the line each card says where it came from.
@Composable
fun glowOnceSeen(
    list: LazyListState,
    fresh: Map<String, String>,
    shown: Boolean,
    onSeen: (Set<String>) -> Unit,
): Map<String, String> {
    val glowing = remember { mutableStateMapOf<String, String>() }
    val waiting by rememberUpdatedState(fresh)
    val inFront by rememberUpdatedState(shown)
    val seen by rememberUpdatedState(onSeen)
    LaunchedEffect(list) {
        snapshotFlow { if (inFront) list.halfShownKeys().filter { it in waiting } else emptyList() }
            .collect { ids ->
                if (ids.isEmpty()) return@collect
                ids.forEach { id -> waiting[id]?.let { glowing[id] = it } }
                seen(ids.toSet())
                launch {
                    delay(NotitiaMotion.ARRIVAL_LINE_MS.toLong())
                    ids.forEach(glowing::remove)
                }
            }
    }
    return glowing
}

// A card that only peeks has not been seen.
private fun LazyListState.halfShownKeys(): List<String> {
    val info = layoutInfo
    return info.visibleItemsInfo
        .filter { item ->
            val inside = minOf(info.viewportEndOffset, item.offset + item.size) - maxOf(info.viewportStartOffset, item.offset)
            inside * 2 >= item.size
        }
        .mapNotNull { it.key as? String }
}

// Meetings arrived out of sight, above or below: a pill says how many, as X does for new posts, and a touch brings the
// first of them. places: where each card is in the list.
@Composable
fun ArrivalsPill(
    list: LazyListState,
    fresh: Map<String, String>,
    places: Map<String, Int>,
    shown: Boolean,
    modifier: Modifier = Modifier,
) {
    val reduced = reducedMotion()
    val waiting by rememberUpdatedState(fresh)
    val inFront by rememberUpdatedState(shown)
    // The place of the first card away, and how many are, or null: a card already half on screen is not away, even
    // before the list hears it was seen.
    val away by remember(places) {
        derivedStateOf {
            val laidOut = list.layoutInfo.visibleItemsInfo.isNotEmpty()
            val ids = waiting.keys - list.halfShownKeys().toSet()
            ids.mapNotNull { places[it] }.sorted().takeIf { inFront && laidOut && it.isNotEmpty() }?.let { it.first() to it.size }
        }
    }
    // The screen's title is the list's first item: the pill stays under it while it shows.
    val under by remember { derivedStateOf { list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == 0 }?.let { it.offset + it.size } ?: 0 } }
    AnimatedContent(
        targetState = away,
        contentKey = { it != null },
        transitionSpec = {
            if (reduced) {
                fadeIn() togetherWith fadeOut()
            } else {
                (fadeIn() + slideInVertically { -it }) togetherWith (fadeOut() + slideOutVertically { -it })
            }
        },
        modifier = modifier.offset { IntOffset(0, under.coerceAtLeast(0)) },
        label = "arrivals",
    ) { state ->
        if (state != null) Pill(list, place = state.first, count = state.second, reduced = reduced)
    }
}

@Composable
private fun Pill(list: LazyListState, place: Int, count: Int, reduced: Boolean) {
    val scope = rememberCoroutineScope()
    val colors = NotitiaTheme.colors
    val spacing = NotitiaTheme.spacing
    val up = place < list.firstVisibleItemIndex
    Surface(
        onClick = { scope.launch { if (reduced) list.scrollToItem(place) else list.animateScrollToItem(place) } },
        // Said as it shows, as a message would be: the card out of sight says nothing.
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        shape = NotitiaTheme.shapes.full,
        color = colors.popup,
        contentColor = colors.accentContent,
        // In dark, the lighter colour lifts it: no shadow, as everywhere else.
        shadowElevation = if (colors.isDark) NotitiaTheme.sizes.none else NotitiaTheme.sizes.raisedShadow,
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(spacing.xs),
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(horizontal = spacing.m, vertical = spacing.s),
        ) {
            Icon(
                painter = painterResource(Res.drawable.arrow_upward),
                contentDescription = null,
                modifier = Modifier.size(NotitiaTheme.sizes.iconSmall).rotate(if (up) 0f else HALF_TURN),
            )
            Text(pluralStringResource(Res.plurals.arrivals_waiting, count, count), style = NotitiaTheme.typography.labelSmall)
        }
    }
}

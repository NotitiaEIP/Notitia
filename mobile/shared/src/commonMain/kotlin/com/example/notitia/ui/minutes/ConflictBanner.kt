package com.example.notitia.ui.minutes

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import com.example.notitia.meeting.ConflictLine
import com.example.notitia.meeting.ConflictSide
import com.example.notitia.meeting.ConflictSubject
import com.example.notitia.ui.theme.NotitiaPreviews
import com.example.notitia.ui.theme.NotitiaTheme
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.close
import notitia.shared.generated.resources.conflict_banner_close
import notitia.shared.generated.resources.conflict_banner_title
import notitia.shared.generated.resources.conflict_kept
import notitia.shared.generated.resources.conflict_kept_one
import notitia.shared.generated.resources.conflict_of_another
import notitia.shared.generated.resources.conflict_of_device
import notitia.shared.generated.resources.conflict_of_this_phone
import notitia.shared.generated.resources.sync_problem
import org.jetbrains.compose.resources.painterResource
import org.jetbrains.compose.resources.stringResource

// The values of the meeting this device and another both wrote, until the user closes it: the version kept is the one
// shown, and the other is said, never lost without a word. Read whole by a screen reader, and as it comes when the
// meeting is open.
@Composable
fun ConflictBanner(lines: List<ConflictLine>, onClose: () -> Unit, modifier: Modifier = Modifier) {
    val colors = NotitiaTheme.colors
    val spacing = NotitiaTheme.spacing
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(NotitiaTheme.shapes.card)
            // Tinted over a card rather than the screen, as « À compléter »: amber text keeps its contrast in light.
            .background(colors.surface)
            .background(colors.amberSoft),
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(start = spacing.l, top = spacing.m, bottom = spacing.l)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(spacing.xs),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(spacing.s), verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    painter = painterResource(Res.drawable.sync_problem),
                    contentDescription = null,
                    tint = colors.amber,
                    modifier = Modifier.size(NotitiaTheme.sizes.icon),
                )
                Text(
                    text = stringResource(Res.string.conflict_banner_title),
                    style = NotitiaTheme.typography.labelSmall,
                    color = colors.amber,
                )
            }
            lines.forEach { line ->
                Text(text = conflictText(line), style = NotitiaTheme.typography.callout, color = colors.text)
            }
        }
        // In the corner, as the tips of iOS: the lines keep the width.
        IconButton(onClick = onClose, modifier = Modifier.size(NotitiaTheme.sizes.touchTarget)) {
            Icon(
                painter = painterResource(Res.drawable.close),
                contentDescription = stringResource(Res.string.conflict_banner_close),
                tint = colors.textSecondary,
                modifier = Modifier.size(NotitiaTheme.sizes.icon),
            )
        }
    }
}

@Composable
private fun conflictText(line: ConflictLine): String {
    val (words, action) = line.subject.words()
    val subject = action?.let { stringResource(words, it) } ?: stringResource(words)
    val (kept, lost) = line.kept to line.lost
    return if (kept != null && lost != null) {
        stringResource(Res.string.conflict_kept, subject, sideText(kept), sideText(lost))
    } else {
        stringResource(Res.string.conflict_kept_one, subject)
    }
}

@Composable
private fun sideText(side: ConflictSide): String = when {
    side.kind == "here" -> stringResource(Res.string.conflict_of_this_phone)
    side.kind == "linked" && side.name != null -> stringResource(Res.string.conflict_of_device, side.name)
    else -> stringResource(Res.string.conflict_of_another)
}

@NotitiaPreviews
@Composable
private fun ConflictBannerPreview() = NotitiaTheme {
    ConflictBanner(
        lines = listOf(
            ConflictLine(
                ConflictSubject("title"),
                kept = ConflictSide("linked", "MacBook de Clément"),
                lost = ConflictSide("here"),
                shown = emptyList(),
            ),
            ConflictLine(
                ConflictSubject("done", "Envoyer le devis"),
                kept = ConflictSide("here"),
                lost = ConflictSide("another"),
                shown = emptyList(),
            ),
        ),
        onClose = {},
        modifier = Modifier.padding(NotitiaTheme.spacing.l),
    )
}

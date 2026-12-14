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
import com.example.notitia.ui.theme.NotitiaPreviews
import com.example.notitia.ui.theme.NotitiaTheme
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.close
import notitia.shared.generated.resources.conflict_action_done
import notitia.shared.generated.resources.conflict_banner_close
import notitia.shared.generated.resources.conflict_banner_title
import notitia.shared.generated.resources.conflict_kept
import notitia.shared.generated.resources.conflict_kept_one
import notitia.shared.generated.resources.conflict_of_another
import notitia.shared.generated.resources.conflict_of_device
import notitia.shared.generated.resources.conflict_of_this_phone
import notitia.shared.generated.resources.conflict_title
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
    val subject = line.subject.let { subject ->
        subject.action?.let { stringResource(subject.text, it) } ?: stringResource(subject.text)
    }
    return when (line) {
        is ConflictLine.Kept -> stringResource(Res.string.conflict_kept, subject, sideText(line.kept), sideText(line.lost))
        is ConflictLine.OneDevice -> stringResource(Res.string.conflict_kept_one, subject)
    }
}

@Composable
private fun sideText(side: ConflictSide): String = when (side) {
    ConflictSide.ThisDevice -> stringResource(Res.string.conflict_of_this_phone)
    is ConflictSide.Linked -> stringResource(Res.string.conflict_of_device, side.name)
    ConflictSide.Another -> stringResource(Res.string.conflict_of_another)
}

@NotitiaPreviews
@Composable
private fun ConflictBannerPreview() = NotitiaTheme {
    ConflictBanner(
        lines = listOf(
            ConflictLine.Kept(
                ConflictSubject(Res.string.conflict_title),
                kept = ConflictSide.Linked("MacBook de Clément"),
                lost = ConflictSide.ThisDevice,
            ),
            ConflictLine.Kept(
                ConflictSubject(Res.string.conflict_action_done, "Envoyer le devis"),
                kept = ConflictSide.ThisDevice,
                lost = ConflictSide.Another,
            ),
        ),
        onClose = {},
        modifier = Modifier.padding(NotitiaTheme.spacing.l),
    )
}

@file:OptIn(ExperimentalMaterial3Api::class)

package com.example.notitia.ui.minutes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import com.example.notitia.meeting.FileWriting
import com.example.notitia.meeting.MeetingFiles
import com.example.notitia.ui.actions.RevealingSheet
import com.example.notitia.ui.actions.SheetReveal
import com.example.notitia.ui.components.NotitiaButton
import com.example.notitia.ui.components.rememberFileShare
import com.example.notitia.ui.components.rememberSecretCopy
import com.example.notitia.ui.theme.NotitiaTheme
import com.example.notitia.ui.theme.shareIcon
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.meeting_send
import notitia.shared.generated.resources.send_file_code_description
import notitia.shared.generated.resources.send_file_copied
import notitia.shared.generated.resources.send_file_copy
import notitia.shared.generated.resources.send_file_detail
import notitia.shared.generated.resources.send_file_detail_no_audio
import notitia.shared.generated.resources.send_file_failed
import notitia.shared.generated.resources.send_file_preparing
import notitia.shared.generated.resources.send_file_retry
import notitia.shared.generated.resources.send_file_share
import notitia.shared.generated.resources.send_file_unavailable
import notitia.shared.generated.resources.send_file_unfinished
import org.jetbrains.compose.resources.painterResource
import org.jetbrains.compose.resources.stringResource

// As a Wi-Fi password is shared: the code large, to read out or copy, then the file handed to the system's share sheet.
// The sheet stays once the file is shared, so the code can still be read out; it closes by a swipe. A sheet made again
// draws a new code for a new file.
@Composable
fun SendFileSheet(
    meeting: String,
    // Its transcription or its minutes are owed: the file holds what is written so far, which only this device goes on
    // with (docs/adr/0020-lien-entre-appareils.md, rule 15).
    unfinished: Boolean,
    files: MeetingFiles,
    reveal: SheetReveal,
    onDismiss: () -> Unit,
) {
    val sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded))
    val share = rememberFileShare()
    val spacing = NotitiaTheme.spacing
    val title = stringResource(Res.string.meeting_send)
    var attempts by remember { mutableIntStateOf(0) }
    val writing by produceState<FileWriting?>(null, meeting, attempts) {
        value = null
        value = files.write(meeting)
    }
    RevealingSheet(sheetState, reveal, onDismiss) { measured ->
        Column(
            modifier = measured
                .fillMaxWidth()
                .semantics { paneTitle = title }
                .windowInsetsPadding(WindowInsets.navigationBars)
                .padding(start = spacing.xl, end = spacing.xl, bottom = spacing.xl),
            verticalArrangement = Arrangement.spacedBy(spacing.l),
        ) {
            Text(title, style = NotitiaTheme.typography.title3)
            when (val written = writing) {
                null -> Preparing()
                is FileWriting.Written -> {
                    val detail = if (written.audio) Res.string.send_file_detail else Res.string.send_file_detail_no_audio
                    Detail(stringResource(detail))
                    Code(written.code)
                    if (unfinished) Detail(stringResource(Res.string.send_file_unfinished))
                    NotitiaButton(
                        text = stringResource(Res.string.send_file_share),
                        onClick = { share(written.path) },
                        icon = painterResource(shareIcon),
                        modifier = Modifier.fillMaxWidth().padding(top = spacing.s),
                    )
                }
                FileWriting.Unavailable -> Detail(stringResource(Res.string.send_file_unavailable))
                FileWriting.Failed -> {
                    Detail(stringResource(Res.string.send_file_failed))
                    NotitiaButton(
                        text = stringResource(Res.string.send_file_retry),
                        onClick = { attempts++ },
                        modifier = Modifier.fillMaxWidth().padding(top = spacing.s),
                    )
                }
            }
        }
    }
}

@Composable
private fun Detail(text: String) {
    Text(text, style = NotitiaTheme.typography.body, color = NotitiaTheme.colors.textSecondary)
}

// In the place of the code, as tall: a few tenths of a second, and the sheet does not jump when the code comes.
@Composable
private fun Preparing() {
    Text(
        text = stringResource(Res.string.send_file_preparing),
        style = NotitiaTheme.typography.body,
        color = NotitiaTheme.colors.textSecondary,
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = NotitiaTheme.sizes.field)
            .wrapContentHeight(Alignment.CenterVertically)
            .semantics { liveRegion = LiveRegionMode.Polite },
    )
}

// Large, in the two groups the core draws. Screen readers spell it, one character at a time.
@Composable
private fun Code(code: String) {
    val colors = NotitiaTheme.colors
    val spacing = NotitiaTheme.spacing
    val copy = rememberSecretCopy()
    var copied by remember(code) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(2.seconds)
            copied = false
        }
    }
    val spelled = stringResource(Res.string.send_file_code_description, code.filter(Char::isLetterOrDigit).toList().joinToString(" "))
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(NotitiaTheme.shapes.field)
            .background(colors.background)
            .padding(start = spacing.l, end = spacing.xs, top = spacing.s, bottom = spacing.s),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = code,
            style = NotitiaTheme.typography.title2,
            modifier = Modifier.weight(1f).clearAndSetSemantics { contentDescription = spelled },
        )
        Text(
            text = stringResource(if (copied) Res.string.send_file_copied else Res.string.send_file_copy),
            style = NotitiaTheme.typography.label,
            color = colors.accentContent,
            modifier = Modifier
                .minimumInteractiveComponentSize()
                .clip(NotitiaTheme.shapes.full)
                .clickable(role = Role.Button) {
                    copy(code)
                    copied = true
                }
                .padding(horizontal = spacing.m),
        )
    }
}

@file:OptIn(ExperimentalMaterial3Api::class)

package com.example.notitia.ui.meetings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.allCaps
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.intl.Locale
import com.example.notitia.meeting.FileOpening
import com.example.notitia.meeting.FileProblem
import com.example.notitia.meeting.MeetingFiles
import com.example.notitia.ui.actions.RevealingSheet
import com.example.notitia.ui.actions.SheetReveal
import com.example.notitia.ui.components.NotitiaButton
import com.example.notitia.ui.theme.NotitiaTheme
import kotlinx.coroutines.launch
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.open_file_code
import notitia.shared.generated.resources.open_file_damaged
import notitia.shared.generated.resources.open_file_deleted
import notitia.shared.generated.resources.open_file_detail
import notitia.shared.generated.resources.open_file_failed
import notitia.shared.generated.resources.open_file_not_a_meeting
import notitia.shared.generated.resources.open_file_open
import notitia.shared.generated.resources.open_file_opening
import notitia.shared.generated.resources.open_file_outdated
import notitia.shared.generated.resources.open_file_title
import notitia.shared.generated.resources.open_file_wrong_code
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.stringResource

// A meeting received as a file, opened by the code its sender gave apart: the code is all there is to do here, so the
// keyboard comes up with the sheet. What another code could mend stays under the field; what it could not closes the
// sheet and is told, as the end of the file.
@Composable
fun OpenFileSheet(
    path: String,
    files: MeetingFiles,
    reveal: SheetReveal,
    onOpened: (meeting: String) -> Unit,
    onTold: (StringResource) -> Unit,
    onDismiss: () -> Unit,
) {
    val sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded))
    val scope = rememberCoroutineScope()
    val spacing = NotitiaTheme.spacing
    val title = stringResource(Res.string.open_file_title)
    val code = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    var opening by remember { mutableStateOf(false) }
    var mendable by remember { mutableStateOf<FileProblem?>(null) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun closeThen(then: () -> Unit) {
        scope.launch { sheetState.hide() }.invokeOnCompletion {
            then()
            onDismiss()
        }
    }
    fun open() {
        if (opening || code.text.isBlank()) return
        opening = true
        mendable = null
        scope.launch {
            when (val opened = files.open(path, code.text.toString())) {
                is FileOpening.Opened -> closeThen { onOpened(opened.meeting) }
                FileOpening.DeletedHere -> closeThen { onTold(Res.string.open_file_deleted) }
                is FileOpening.Refused -> when (opened.problem) {
                    FileProblem.WrongCode, FileProblem.Failed -> mendable = opened.problem
                    else -> closeThen { onTold(opened.problem.message) }
                }
            }
            opening = false
        }
    }
    RevealingSheet(sheetState, reveal, onDismiss) { measured ->
        Column(
            modifier = measured
                .fillMaxWidth()
                .semantics { paneTitle = title }
                .windowInsetsPadding(WindowInsets.navigationBars)
                .imePadding()
                .padding(start = spacing.xl, end = spacing.xl, bottom = spacing.xl),
            verticalArrangement = Arrangement.spacedBy(spacing.l),
        ) {
            Text(title, style = NotitiaTheme.typography.title3)
            Text(
                text = stringResource(Res.string.open_file_detail),
                style = NotitiaTheme.typography.body,
                color = NotitiaTheme.colors.textSecondary,
            )
            val problem = mendable
            OutlinedTextField(
                state = code,
                label = { Text(stringResource(Res.string.open_file_code)) },
                // As the sender reads it: the core takes it in any case, with or without its dash.
                inputTransformation = InputTransformation.allCaps(Locale.current),
                lineLimits = TextFieldLineLimits.SingleLine,
                textStyle = NotitiaTheme.typography.title3,
                isError = problem == FileProblem.WrongCode,
                supportingText = problem?.let { { Text(stringResource(it.message)) } },
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Characters,
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Ascii,
                    imeAction = ImeAction.Go,
                ),
                onKeyboardAction = { open() },
                enabled = !opening,
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
            )
            NotitiaButton(
                text = stringResource(if (opening) Res.string.open_file_opening else Res.string.open_file_open),
                onClick = ::open,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

private val FileProblem.message: StringResource
    get() = when (this) {
        FileProblem.WrongCode -> Res.string.open_file_wrong_code
        FileProblem.NotAMeeting -> Res.string.open_file_not_a_meeting
        FileProblem.ThisAppOutdated -> Res.string.open_file_outdated
        FileProblem.Damaged -> Res.string.open_file_damaged
        FileProblem.Failed -> Res.string.open_file_failed
    }

package com.example.notitia.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import com.example.notitia.meeting.LinkProblem
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Linking
import com.example.notitia.meeting.SyncProblem
import com.example.notitia.ui.components.CardChevron
import com.example.notitia.ui.components.Destruction
import com.example.notitia.ui.components.DestructiveConfirmation
import com.example.notitia.ui.components.NotitiaButton
import com.example.notitia.ui.components.PermissionAccess
import com.example.notitia.ui.components.QrViewfinder
import com.example.notitia.ui.components.cardShadow
import com.example.notitia.ui.components.rememberLinkAccess
import com.example.notitia.ui.components.rememberLocalNetworkAccess
import com.example.notitia.ui.components.rememberToday
import com.example.notitia.ui.meetings.MeetingDay
import com.example.notitia.ui.meetings.clockTime
import com.example.notitia.ui.meetings.shortDateLabel
import com.example.notitia.ui.theme.NotitiaPreviews
import com.example.notitia.ui.theme.NotitiaTheme
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.datetime.TimeZone
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.devices_problem_unreachable
import notitia.shared.generated.resources.devices_problem_this_app_outdated
import notitia.shared.generated.resources.devices_problem_other_app_outdated
import notitia.shared.generated.resources.devices_problem_removed
import notitia.shared.generated.resources.devices_problem_not_recognised
import notitia.shared.generated.resources.devices_problem_locked
import notitia.shared.generated.resources.sync_problem
import notitia.shared.generated.resources.check_circle
import notitia.shared.generated.resources.devices_back_description
import notitia.shared.generated.resources.devices_by_hand_line
import notitia.shared.generated.resources.devices_forget
import notitia.shared.generated.resources.devices_forget_confirm
import notitia.shared.generated.resources.devices_forget_message
import notitia.shared.generated.resources.devices_forget_row
import notitia.shared.generated.resources.devices_forget_title
import notitia.shared.generated.resources.devices_link
import notitia.shared.generated.resources.devices_link_footer
import notitia.shared.generated.resources.devices_network_allow
import notitia.shared.generated.resources.devices_network_off
import notitia.shared.generated.resources.devices_never_synced
import notitia.shared.generated.resources.devices_none
import notitia.shared.generated.resources.devices_private
import notitia.shared.generated.resources.devices_sync_automatic
import notitia.shared.generated.resources.devices_sync_automatic_off
import notitia.shared.generated.resources.devices_sync_automatic_on
import notitia.shared.generated.resources.devices_sync_now
import notitia.shared.generated.resources.devices_synced_date
import notitia.shared.generated.resources.devices_synced_today
import notitia.shared.generated.resources.devices_synced_weekday
import notitia.shared.generated.resources.devices_synced_yesterday
import notitia.shared.generated.resources.devices_syncing
import notitia.shared.generated.resources.info
import notitia.shared.generated.resources.link_broken
import notitia.shared.generated.resources.link_connecting
import notitia.shared.generated.resources.link_connecting_detail
import notitia.shared.generated.resources.link_cut
import notitia.shared.generated.resources.link_expired
import notitia.shared.generated.resources.link_linked
import notitia.shared.generated.resources.link_linked_unnamed
import notitia.shared.generated.resources.link_locked
import notitia.shared.generated.resources.link_not_recognised
import notitia.shared.generated.resources.link_other_app_outdated
import notitia.shared.generated.resources.link_removed
import notitia.shared.generated.resources.link_retry
import notitia.shared.generated.resources.link_this_app_outdated
import notitia.shared.generated.resources.link_unreachable
import notitia.shared.generated.resources.lock
import notitia.shared.generated.resources.scan_access
import notitia.shared.generated.resources.scan_access_settings
import notitia.shared.generated.resources.scan_foreign
import notitia.shared.generated.resources.scan_hint
import notitia.shared.generated.resources.scan_title
import notitia.shared.generated.resources.scan_viewfinder
import notitia.shared.generated.resources.settings
import notitia.shared.generated.resources.settings_back_description
import notitia.shared.generated.resources.settings_devices
import notitia.shared.generated.resources.weekdays_in_sentence
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.painterResource
import org.jetbrains.compose.resources.stringArrayResource
import org.jetbrains.compose.resources.stringResource

// As « Mes appareils » on the computer, and the linked devices of WhatsApp: each device with how it last synced, opened
// on its own page, and a computer linked by the QR it shows. Where a linking stands shows on top, until the page is left.
// The camera and the local network are asked for when the user touches « Relier un ordinateur », never before: onScan
// opens the camera once allowed. syncing: the key of the device a synchronisation is carried with, problems what keeps
// each from syncing.
@Composable
fun DevicesScreen(
    devices: List<LinkedDevice>,
    linking: Linking,
    canLink: Boolean,
    onScan: () -> Unit,
    onOpen: (LinkedDevice) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    syncing: String? = null,
    problems: Map<String, SyncProblem> = emptyMap(),
) {
    val spacing = NotitiaTheme.spacing
    val access = rememberLinkAccess()
    val network = rememberLocalNetworkAccess()
    var refused by remember { mutableStateOf(false) }
    val shownSyncing = shownAfter(syncing, SYNCING_SHOWN_AFTER)
    val today = rememberToday()
    val now = remember(today, devices) { Clock.System.now() }
    val zone = remember(today) { TimeZone.currentSystemDefault() }
    SettingsFrame(
        back = stringResource(Res.string.settings),
        backDescription = stringResource(Res.string.settings_back_description),
        title = stringResource(Res.string.settings_devices),
        onBack = onBack,
        modifier = modifier,
    ) {
        if (linking != Linking.Idle) LinkStatus(linking, Modifier.padding(top = spacing.xl))
        SettingsGroup(title = null) {
            if (devices.isEmpty()) {
                Text(
                    text = stringResource(Res.string.devices_none),
                    style = NotitiaTheme.typography.body,
                    color = NotitiaTheme.colors.textSecondary,
                    modifier = Modifier.padding(horizontal = spacing.l, vertical = spacing.m),
                )
            }
            devices.forEachIndexed { index, device ->
                if (index > 0) RowDivider()
                val line = syncLine(device.syncedAt, device.key == shownSyncing, now, zone).text()
                SettingRow(
                    label = device.name,
                    detail = if (device.syncByHand) stringResource(Res.string.devices_by_hand_line, line) else line,
                    modifier = Modifier.clickable(role = Role.Button) { onOpen(device) },
                ) {
                    CardChevron()
                }
            }
        }
        // Under the group, as iOS says what keeps a setting from working. The local network refused is said below, and
        // the syncs try nothing meanwhile: no device is then said in trouble.
        if (network.granted) {
            devices.forEach { device -> problems[device.key]?.let { ProblemNote(it, device.name) } }
        }
        if (canLink && devices.isNotEmpty() && !network.granted && !(refused && !access.granted)) NetworkOff(network)
        // Refused once, the system asks no more: the settings are where it is undone, and coming back reads it again.
        if (canLink && refused && !access.granted) {
            Text(
                text = stringResource(Res.string.scan_access),
                style = NotitiaTheme.typography.body,
                modifier = Modifier.padding(top = spacing.xl),
            )
            NotitiaButton(
                text = stringResource(Res.string.scan_access_settings),
                onClick = access::openSettings,
                modifier = Modifier.fillMaxWidth().padding(top = spacing.l),
            )
        } else if (canLink && linking != Linking.Connecting) {
            NotitiaButton(
                text = stringResource(if (linking is Linking.Failed) Res.string.link_retry else Res.string.devices_link),
                onClick = { access.request { granted -> if (granted) onScan() else refused = true } },
                modifier = Modifier.fillMaxWidth().padding(top = spacing.xl),
            )
        }
        if (canLink) {
            SettingsNote(
                icon = Res.drawable.info,
                text = stringResource(Res.string.devices_link_footer),
                tint = NotitiaTheme.colors.textSecondary,
                modifier = Modifier.padding(top = spacing.s),
            )
        }
        // Violet, as everywhere the app shows that the meetings stay the user's (DESIGN.md, principle 6).
        SettingsNote(
            icon = Res.drawable.lock,
            text = stringResource(Res.string.devices_private),
            tint = NotitiaTheme.colors.accentContent,
            modifier = Modifier.padding(top = spacing.xl),
        )
    }
}

// One linked device, as a paired device in the iPhone's settings: how this phone syncs with it, then, apart and in red,
// what removes it. Without the local network nothing can be tried: the page says so, and offers it, rather than a touch
// that could only fail. canSync: this app carries syncs, which the iPhone does not before T-128. asking: the
// synchronisation the user asked for with it runs.
@Composable
fun DeviceScreen(
    device: LinkedDevice,
    canSync: Boolean,
    onSyncByHand: (Boolean) -> Unit,
    onSyncNow: () -> Unit,
    onForget: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    syncing: Boolean = false,
    asking: Boolean = false,
    problem: SyncProblem? = null,
) {
    val network = rememberLocalNetworkAccess()
    val today = rememberToday()
    val now = remember(today, device) { Clock.System.now() }
    val zone = remember(today) { TimeZone.currentSystemDefault() }
    val shownSyncing = shownAfter(device.key.takeIf { syncing }, SYNCING_SHOWN_AFTER) != null
    var asked by remember { mutableStateOf(false) }
    var forgetRow by remember { mutableStateOf<Rect?>(null) }
    SettingsFrame(
        back = stringResource(Res.string.settings_devices),
        backDescription = stringResource(Res.string.devices_back_description),
        title = device.name,
        onBack = onBack,
        modifier = modifier,
    ) {
        if (canSync) {
            SyncGroup(device, shownSyncing, now, zone, network.granted, asking, onSyncByHand, onSyncNow)
            if (network.granted) problem?.let { ProblemNote(it, device.name) } else NetworkOff(network)
        }
        SettingsGroup(title = null) {
            ActionRow(
                text = stringResource(Res.string.devices_forget_row),
                color = NotitiaTheme.colors.red,
                onClick = { asked = true },
                modifier = Modifier.onGloballyPositioned { forgetRow = it.boundsInWindow() },
            )
        }
    }
    DestructiveConfirmation(
        destruction = if (asked) {
            Destruction(
                title = stringResource(Res.string.devices_forget_title, device.name),
                message = stringResource(Res.string.devices_forget_message),
                confirm = stringResource(Res.string.devices_forget_confirm),
                shortConfirm = stringResource(Res.string.devices_forget),
            )
        } else {
            null
        },
        anchor = forgetRow,
        onConfirm = {
            asked = false
            onForget()
        },
        onDismiss = { asked = false },
    )
}

// The switch, its last sync under it, and « Synchroniser maintenant » in the same card while it is off.
@Composable
private fun SyncGroup(
    device: LinkedDevice,
    syncing: Boolean,
    now: Instant,
    zone: TimeZone,
    networkGranted: Boolean,
    asking: Boolean,
    onSyncByHand: (Boolean) -> Unit,
    onSyncNow: () -> Unit,
) {
    SettingsGroup(
        title = null,
        footer = stringResource(
            if (device.syncByHand) Res.string.devices_sync_automatic_off else Res.string.devices_sync_automatic_on,
        ),
    ) {
        SwitchRow(
            label = stringResource(Res.string.devices_sync_automatic),
            detail = syncLine(device.syncedAt, syncing, now, zone).text(),
            checked = !device.syncByHand,
            onCheckedChange = { onSyncByHand(!it) },
        )
        if (device.syncByHand && networkGranted) {
            RowDivider()
            ActionRow(
                text = stringResource(if (asking) Res.string.devices_syncing else Res.string.devices_sync_now),
                color = if (asking) NotitiaTheme.colors.textSecondary else NotitiaTheme.colors.accentContent,
                enabled = !asking,
                onClick = onSyncNow,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}

// A row that does something rather than opens a page, as the action cells of iOS: its colour says what it does.
@Composable
private fun ActionRow(
    text: String,
    color: Color,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    Text(
        text = text,
        style = NotitiaTheme.typography.body,
        color = color,
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = NotitiaTheme.sizes.field)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .wrapContentHeight(Alignment.CenterVertically)
            .padding(horizontal = NotitiaTheme.spacing.l, vertical = NotitiaTheme.spacing.m),
    )
}

// Under the group, as iOS says what keeps a setting from working.
@Composable
private fun ProblemNote(problem: SyncProblem, name: String) {
    SettingsNote(
        icon = Res.drawable.sync_problem,
        text = stringResource(problem.text, name),
        tint = NotitiaTheme.colors.amber,
        style = NotitiaTheme.typography.body,
        color = NotitiaTheme.colors.text,
        modifier = Modifier
            .padding(top = NotitiaTheme.spacing.m)
            .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
    )
}

// Taken back in the system's settings, or by Android from an app left unused: the syncs try nothing meanwhile.
@Composable
private fun NetworkOff(network: PermissionAccess) {
    var refused by remember { mutableStateOf(false) }
    Text(
        text = stringResource(Res.string.devices_network_off),
        style = NotitiaTheme.typography.body,
        modifier = Modifier.padding(top = NotitiaTheme.spacing.xl),
    )
    NotitiaButton(
        text = stringResource(if (refused) Res.string.scan_access_settings else Res.string.devices_network_allow),
        onClick = { if (refused) network.openSettings() else network.request { granted -> refused = !granted } },
        modifier = Modifier.fillMaxWidth().padding(top = NotitiaTheme.spacing.l),
    )
}

private val SyncProblem.text: StringResource
    get() = when (this) {
        SyncProblem.Unreachable -> Res.string.devices_problem_unreachable
        SyncProblem.ThisAppOutdated -> Res.string.devices_problem_this_app_outdated
        SyncProblem.OtherAppOutdated -> Res.string.devices_problem_other_app_outdated
        SyncProblem.Removed -> Res.string.devices_problem_removed
        SyncProblem.NotRecognised -> Res.string.devices_problem_not_recognised
        SyncProblem.Locked -> Res.string.devices_problem_locked
    }

// Told by screen readers as it changes: the linking goes on while the user does something else.
@Composable
private fun LinkStatus(linking: Linking, modifier: Modifier = Modifier) {
    val colors = NotitiaTheme.colors
    val (title, detail) = when (linking) {
        Linking.Idle -> return
        Linking.Connecting -> stringResource(Res.string.link_connecting) to stringResource(Res.string.link_connecting_detail)
        is Linking.Linked -> {
            val named = linking.device?.name
            (if (named != null) stringResource(Res.string.link_linked, named) else stringResource(Res.string.link_linked_unnamed)) to null
        }
        is Linking.Failed -> stringResource(linking.problem.message) to null
    }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .cardShadow(NotitiaTheme.shapes.card)
            .background(colors.surface)
            .padding(NotitiaTheme.spacing.l)
            .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(NotitiaTheme.spacing.m),
    ) {
        if (linking is Linking.Linked) {
            Icon(
                painter = painterResource(Res.drawable.check_circle),
                contentDescription = null,
                tint = colors.green,
                modifier = Modifier.size(NotitiaTheme.sizes.icon),
            )
        }
        Column(verticalArrangement = Arrangement.spacedBy(NotitiaTheme.spacing.xxs)) {
            Text(text = title, style = NotitiaTheme.typography.body)
            if (detail != null) {
                Text(text = detail, style = NotitiaTheme.typography.caption, color = colors.textSecondary)
            }
        }
    }
}

// A synchronisation with nothing to tell lasts milliseconds, each minute: only a longer one shows.
private val SYNCING_SHOWN_AFTER = 600.milliseconds

// value once it has stayed for after; nothing at once when it goes or changes.
@Composable
private fun shownAfter(value: String?, after: Duration): String? {
    var shown by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(value) {
        shown = null
        if (value != null) {
            delay(after)
            shown = value
        }
    }
    return shown
}

@Composable
private fun SyncLine.text(): String = when (this) {
    SyncLine.Syncing -> stringResource(Res.string.devices_syncing)
    SyncLine.Never -> stringResource(Res.string.devices_never_synced)
    is SyncLine.Synced -> when (val on = day) {
        is MeetingDay.Today -> stringResource(Res.string.devices_synced_today, clockTime(on.time))
        is MeetingDay.Yesterday -> stringResource(Res.string.devices_synced_yesterday, clockTime(on.time))
        is MeetingDay.ThisWeek ->
            stringResource(Res.string.devices_synced_weekday, stringArrayResource(Res.array.weekdays_in_sentence)[on.dayOfWeek.ordinal])
        is MeetingDay.Earlier -> stringResource(Res.string.devices_synced_date, shortDateLabel(on.date))
    }
}

private val LinkProblem.message: StringResource
    get() = when (this) {
        LinkProblem.Unreachable -> Res.string.link_unreachable
        LinkProblem.Expired -> Res.string.link_expired
        LinkProblem.ThisAppOutdated -> Res.string.link_this_app_outdated
        LinkProblem.OtherAppOutdated -> Res.string.link_other_app_outdated
        LinkProblem.Removed -> Res.string.link_removed
        LinkProblem.NotRecognised -> Res.string.link_not_recognised
        LinkProblem.Locked -> Res.string.link_locked
        LinkProblem.Cut -> Res.string.link_cut
        LinkProblem.Broken -> Res.string.link_broken
    }

// The camera, once allowed. onRead is false for a QR that is not Notitia's, and the camera goes on looking; true once
// the linking runs, and onLinking goes back to the devices, where it shows.
@Composable
fun ScanScreen(
    onRead: suspend (String) -> Boolean,
    onLinking: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val spacing = NotitiaTheme.spacing
    val scope = rememberCoroutineScope()
    var foreign by remember { mutableStateOf(false) }
    val access = rememberLinkAccess()
    // Restored after its process ended, the camera taken back in the system's settings meanwhile: back to the page
    // that asks for it, rather than a frame that stays dark.
    LaunchedEffect(access.granted) {
        if (!access.granted) onBack()
    }
    SettingsFrame(
        back = stringResource(Res.string.settings_devices),
        backDescription = stringResource(Res.string.devices_back_description),
        title = stringResource(Res.string.scan_title),
        onBack = onBack,
        modifier = modifier,
    ) {
        val viewfinder = stringResource(Res.string.scan_viewfinder)
        QrViewfinder(
            onRead = { text ->
                scope.launch {
                    if (onRead(text)) onLinking() else foreign = true
                }
            },
            modifier = Modifier
                .padding(top = spacing.xl)
                .fillMaxWidth()
                .aspectRatio(1f)
                .clip(NotitiaTheme.shapes.card)
                .background(NotitiaTheme.colors.surface)
                .semantics { contentDescription = viewfinder },
        )
        Text(
            text = stringResource(if (foreign) Res.string.scan_foreign else Res.string.scan_hint),
            style = NotitiaTheme.typography.callout,
            color = NotitiaTheme.colors.textSecondary,
            modifier = Modifier
                .padding(top = spacing.l)
                .align(Alignment.CenterHorizontally)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
}

@NotitiaPreviews
@Composable
private fun DevicesScreenPreview() = NotitiaTheme {
    DevicesScreen(
        devices = listOf(
            LinkedDevice(key = "preview", device = "computer-1", name = "MacBook de Clément", syncedAt = Clock.System.now()),
            LinkedDevice(key = "phone", device = "phone-2", name = "Pixel de Lucas"),
        ),
        linking = Linking.Failed(LinkProblem.Unreachable),
        canLink = true,
        onScan = {},
        onOpen = {},
        onBack = {},
        modifier = Modifier.background(NotitiaTheme.colors.background),
        problems = mapOf("preview" to SyncProblem.Unreachable),
    )
}

@NotitiaPreviews
@Composable
private fun DeviceScreenByHandPreview() = NotitiaTheme {
    DeviceScreen(
        device = LinkedDevice(
            key = "preview",
            device = "computer-1",
            name = "MacBook de Clément",
            syncedAt = Clock.System.now(),
            syncByHand = true,
        ),
        canSync = true,
        onSyncByHand = {},
        onSyncNow = {},
        onForget = {},
        onBack = {},
        modifier = Modifier.background(NotitiaTheme.colors.background),
        problem = SyncProblem.Unreachable,
    )
}

@NotitiaPreviews
@Composable
private fun DevicesScreenEmptyPreview() = NotitiaTheme {
    DevicesScreen(
        devices = emptyList(),
        linking = Linking.Connecting,
        canLink = true,
        onScan = {},
        onOpen = {},
        onBack = {},
        modifier = Modifier.background(NotitiaTheme.colors.background),
    )
}

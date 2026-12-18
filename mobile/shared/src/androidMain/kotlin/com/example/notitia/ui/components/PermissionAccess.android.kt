package com.example.notitia.ui.components

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.ManagedActivityResultLauncher
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.example.notitia.bridge.LOCAL_NETWORK
import com.example.notitia.bridge.reachesLocalNetwork

// Before Android 13 there is no question to ask: notifications are on unless turned off in the settings.
@Composable
actual fun rememberNotificationAccess(): PermissionAccess = rememberPermissionAccess(
    permissions = listOfNotNull(
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Manifest.permission.POST_NOTIFICATIONS else null,
    ),
    allowed = { NotificationManagerCompat.from(it).areNotificationsEnabled() },
    settings = {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, it.packageName)
        } else {
            appDetails(it)
        }
    },
)

@Composable
actual fun rememberMicrophoneAccess(): PermissionAccess = rememberPermissionAccess(
    permissions = listOf(Manifest.permission.RECORD_AUDIO),
    allowed = { it.allows(Manifest.permission.RECORD_AUDIO) },
    settings = ::appDetails,
)

// Android 17 guards the local network for an app that targets it: without it, the connection to the computer only
// times out. Both are asked at once, when the user scans.
@Composable
actual fun rememberLinkAccess(): PermissionAccess {
    val needed = remember { listOfNotNull(Manifest.permission.CAMERA, LOCAL_NETWORK) }
    return rememberPermissionAccess(
        permissions = needed,
        allowed = { context -> needed.all(context::allows) },
        settings = ::appDetails,
    )
}

// The same question the syncs ask of the dialer, so the screen and the syncs never disagree.
@Composable
actual fun rememberLocalNetworkAccess(): PermissionAccess = rememberPermissionAccess(
    permissions = listOfNotNull(LOCAL_NETWORK),
    allowed = ::reachesLocalNetwork,
    settings = ::appDetails,
)

private fun Context.allows(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

private fun appDetails(context: Context) =
    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))

@Composable
private fun rememberPermissionAccess(
    // Asked together, the system's way; none to ask where the system grants it without a question.
    permissions: List<String>,
    allowed: (Context) -> Boolean,
    settings: (Context) -> Intent,
): PermissionAccess {
    val context = LocalContext.current
    val access = remember(context) { AndroidPermissionAccess(context, permissions, allowed, settings) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { access.answered() }
    SideEffect { access.launcher = launcher }
    LifecycleResumeEffect(access) {
        access.refresh()
        onPauseOrDispose {}
    }
    return access
}

private class AndroidPermissionAccess(
    private val context: Context,
    private val permissions: List<String>,
    private val allowed: (Context) -> Boolean,
    private val settings: (Context) -> Intent,
) : PermissionAccess {
    override var granted by mutableStateOf(allowed(context))
        private set
    var launcher: ManagedActivityResultLauncher<Array<String>, Map<String, Boolean>>? = null
    private var onResult: ((Boolean) -> Unit)? = null

    fun refresh() {
        granted = allowed(context)
    }

    fun answered() {
        refresh()
        onResult?.invoke(granted)
        onResult = null
    }

    override fun request(onResult: (granted: Boolean) -> Unit) {
        refresh()
        val launcher = launcher
        if (granted || permissions.isEmpty() || launcher == null) {
            onResult(granted)
        } else {
            this.onResult = onResult
            launcher.launch(permissions.toTypedArray())
        }
    }

    override fun openSettings() = context.startActivity(settings(context))
}

package com.example.notitia.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import platform.Foundation.NSURL
import platform.UIKit.UIActivityViewController
import platform.UIKit.popoverPresentationController

// Called by no screen yet: the iPhone keeps no file of a meeting until it has its own sheet (MeetingFiles.canSend).
@Composable
actual fun rememberFileShare(): (path: String) -> Unit = remember {
    { path ->
        topController()?.let { top ->
            val sheet = UIActivityViewController(activityItems = listOf(NSURL.fileURLWithPath(path)), applicationActivities = null)
            // An iPad shows it as a popover, which needs an anchor or it crashes.
            sheet.popoverPresentationController?.sourceView = top.view
            top.presentViewController(sheet, animated = true, completion = null)
        }
    }
}

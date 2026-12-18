package com.example.notitia.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import platform.UIKit.UIPasteboard

// Called by no screen yet, as the file it opens (rememberFileShare).
@Composable
actual fun rememberSecretCopy(): (text: String) -> Unit = remember {
    { text -> UIPasteboard.generalPasteboard.string = text }
}

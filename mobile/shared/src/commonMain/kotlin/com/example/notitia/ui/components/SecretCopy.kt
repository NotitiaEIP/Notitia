package com.example.notitia.ui.components

import androidx.compose.runtime.Composable

// Puts a secret on the clipboard, marked as one: Android 13+ hides it in its preview, and a keyboard that keeps the
// clipboard in its cloud leaves it out.
@Composable
expect fun rememberSecretCopy(): (text: String) -> Unit

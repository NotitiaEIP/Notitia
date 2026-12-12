package com.example.notitia.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

// What the back camera sees, and the text of each QR it reads there, once per QR in view: a code held in front of it
// is not read again at every frame. Shown only once the camera is allowed (rememberLinkAccess).
@Composable
expect fun QrViewfinder(onRead: (String) -> Unit, modifier: Modifier = Modifier)

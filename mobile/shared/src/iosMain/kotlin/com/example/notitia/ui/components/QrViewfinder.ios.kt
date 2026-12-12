package com.example.notitia.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

// The iPhone links nothing yet (T-128): its Notitia offers no dialer, so no screen shows this.
@Composable
actual fun QrViewfinder(onRead: (String) -> Unit, modifier: Modifier) = Box(modifier)

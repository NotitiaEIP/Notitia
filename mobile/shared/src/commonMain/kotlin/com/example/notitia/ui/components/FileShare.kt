package com.example.notitia.ui.components

import androidx.compose.runtime.Composable

// Hands a file to the system's share sheet: the user picks the app, Notitia sends nothing itself (product rule 1). The
// file alone, no text beside it: the code that opens it never travels with it.
@Composable
expect fun rememberFileShare(): (path: String) -> Unit

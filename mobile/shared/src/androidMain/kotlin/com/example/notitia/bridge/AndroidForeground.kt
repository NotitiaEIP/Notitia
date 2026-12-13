package com.example.notitia.bridge

import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

// Whether one of the app's screens is in front of the user. The system waits 700 ms before it says the app left, so a
// rotation is no return to the foreground. Made on the main thread, which the lifecycle asks.
fun appInForeground(): StateFlow<Boolean> {
    val shown = MutableStateFlow(false)
    ProcessLifecycleOwner.get().lifecycle.addObserver(
        object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                shown.value = true
            }

            override fun onStop(owner: LifecycleOwner) {
                shown.value = false
            }
        },
    )
    return shown.asStateFlow()
}

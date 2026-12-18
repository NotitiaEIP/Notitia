package com.example.notitia.meeting

// Where a meeting new on this device came from: a device linked to this one, named by its key, or a file opened here.
sealed interface Origin {
    data class Device(val key: String) : Origin

    data object File : Origin
}

// A meeting as it arrives on this device, told once.
data class Arrived(val meeting: String, val origin: Origin)

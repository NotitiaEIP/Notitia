package com.example.notitia.meeting

import kotlin.time.Duration
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Where a meeting stands, as the core tells it beside the meeting (core/src/stage.rs, ADR 0025): from what it holds,
// the engines of this device and the pace it saw. Data alone: the words are the screens'.
@Serializable
sealed interface MeetingStage {
    // What it still owes: a file sent now would go without it.
    sealed interface Owed : MeetingStage

    // left once the core has seen its pace.
    @Serializable
    @SerialName("hearing")
    data class Hearing(
        @SerialName("heardMs") @Serializable(Milliseconds::class) val heard: Duration,
        @SerialName("leftMs") @Serializable(Milliseconds::class) val left: Duration? = null,
    ) : Owed

    @Serializable
    @SerialName("waitingToHear")
    data object WaitingToHear : Owed

    @Serializable
    @SerialName("writing")
    data object Writing : Owed

    @Serializable
    @SerialName("waitingToWrite")
    data object WaitingToWrite : Owed

    // Owed by the device that recorded it, which alone hears it and writes its minutes: device as LinkedDevice.device.
    @Serializable
    @SerialName("elsewhere")
    data class Elsewhere(val device: String, val owes: Owes) : Owed

    @Serializable
    @SerialName("failed")
    data object Failed : MeetingStage

    @Serializable
    @SerialName("neverWritten")
    data object NeverWritten : MeetingStage

    // Minutes of no word, as the engine failed on every passage: not a meeting where nothing was said.
    @Serializable
    @SerialName("nothingHeard")
    data object NothingHeard : MeetingStage

    // Never told: a meeting the core says nothing of is ready.
    @Serializable
    @SerialName("ready")
    data object Ready : MeetingStage
}

@Serializable
enum class Owes {
    @SerialName("transcript")
    Transcript,

    @SerialName("minutes")
    Minutes,
}

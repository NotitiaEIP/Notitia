package com.example.notitia.recording

import com.example.notitia.bridge.bytes
import com.example.notitia.meeting.RecorderState
import com.example.notitia.meeting.Recording
import com.example.notitia.meeting.RecordingProblem
import kotlin.concurrent.Volatile
import kotlin.coroutines.resume
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.convert
import kotlinx.cinterop.get
import kotlinx.cinterop.pointed
import kotlinx.cinterop.value
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import platform.AVFAudio.AVAudioApplication
import platform.AVFAudio.AVAudioConverter
import platform.AVFAudio.AVAudioConverterInputStatus_HaveData
import platform.AVFAudio.AVAudioConverterInputStatus_NoDataNow
import platform.AVFAudio.AVAudioEngine
import platform.AVFAudio.AVAudioFormat
import platform.AVFAudio.AVAudioPCMBuffer
import platform.AVFAudio.AVAudioPCMFormatInt16
import platform.AVFAudio.AVAudioSession
import platform.AVFAudio.AVAudioSessionCategoryRecord
import platform.AVFAudio.AVAudioSessionInterruptionNotification
import platform.AVFAudio.AVAudioSessionInterruptionOptionKey
import platform.AVFAudio.AVAudioSessionInterruptionOptionShouldResume
import platform.AVFAudio.AVAudioSessionInterruptionTypeBegan
import platform.AVFAudio.AVAudioSessionInterruptionTypeEnded
import platform.AVFAudio.AVAudioSessionInterruptionTypeKey
import platform.AVFAudio.AVAudioSessionMediaServicesWereResetNotification
import platform.AVFAudio.AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation
import platform.AVFAudio.inputAvailable
import platform.AVFAudio.sampleRate
import platform.AVFAudio.setActive
import platform.Foundation.NSData
import platform.Foundation.NSNotification
import platform.Foundation.NSNotificationCenter
import platform.Foundation.NSNumber
import platform.Foundation.create
import platform.darwin.NSObjectProtocol

private const val CHECK_MS = 100L

// Goes on with the screen locked: Info.plist declares the audio background mode, which iOS grants for as long as the
// microphone runs.
class IosMicrophone : Microphone {
    override suspend fun listen(isPaused: () -> Boolean, onAudio: (ByteArray) -> Unit) = withContext(Dispatchers.IO) {
        if (!allowed()) throw MicrophoneException(RecordingProblem.Denied)
        val ear = Ear(onAudio)
        try {
            while (isActive) {
                if (isPaused()) ear.rest() else ear.listen()
                delay(CHECK_MS)
            }
        } finally {
            ear.close()
        }
    }

    // Asks the user the first time, then answers at once.
    private suspend fun allowed(): Boolean = suspendCancellableCoroutine { waiting ->
        AVAudioApplication.requestRecordPermissionWithCompletionHandler { waiting.resume(it) }
    }
}

// The microphone of one take. listen, rest and close come from one coroutine; the sound and the notifications come from
// threads of the system.
@OptIn(ExperimentalForeignApi::class)
private class Ear(private val onAudio: (ByteArray) -> Unit) {
    private val session = AVAudioSession.sharedInstance()
    private var engine: AVAudioEngine? = null

    // A call, or another app that took the microphone.
    @Volatile
    private var interrupted = false

    // The sound services of the system started again: the engine holds nothing any more, whatever it says.
    @Volatile
    private var reset = false

    private val watches = listOf(
        watch(AVAudioSessionInterruptionNotification) {
            when (it.interruption()) {
                AVAudioSessionInterruptionTypeBegan -> interrupted = true
                AVAudioSessionInterruptionTypeEnded -> interrupted = false
            }
        },
        watch(AVAudioSessionMediaServicesWereResetNotification) { reset = true },
    )

    fun listen() {
        if (interrupted) throw MicrophoneException(RecordingProblem.Busy)
        // A headset plugged in or out stops the engine: another starts, on the microphone there is now.
        if (engine?.running == true && !reset) return
        stop()
        reset = false
        start()
    }

    // Lets the microphone go, so the system indicator goes out too. A call that comes meanwhile takes nothing.
    fun rest() {
        interrupted = false
        if (engine != null) letGo()
    }

    fun close() {
        watches.forEach(NSNotificationCenter.defaultCenter::removeObserver)
        // Interrupted, iOS already took the session, and tells the app when it may go on only if the app did not give
        // the session up itself.
        if (interrupted) stop() else letGo()
    }

    private fun start() {
        // A call that only rings leaves the recording alone: only one that is answered cuts it.
        session.setPrefersNoInterruptionsFromSystemAlerts(true, error = null)
        if (!session.setCategory(AVAudioSessionCategoryRecord, error = null)) {
            throw MicrophoneException(RecordingProblem.Unavailable)
        }
        if (!session.setActive(true, error = null)) throw MicrophoneException(RecordingProblem.Busy)
        // Without an input, asking the engine for its microphone would end the app.
        if (!session.inputAvailable) throw MicrophoneException(RecordingProblem.Unavailable)
        val started = AVAudioEngine()
        engine = started
        val downsampler = Downsampler()
        // In the microphone's own format, the only one it takes, and about a tenth of a second at a time.
        val frames = session.sampleRate / 10
        started.inputNode.installTapOnBus(0u, bufferSize = frames.toUInt(), format = null) { heard, _ ->
            heard?.let(downsampler::convert)?.let(onAudio)
        }
        started.prepare()
        if (!started.startAndReturnError(null)) throw MicrophoneException(RecordingProblem.Busy)
    }

    private fun stop() {
        engine?.run {
            inputNode.removeTapOnBus(0u)
            stop()
        }
        engine = null
    }

    private fun letGo() {
        stop()
        session.setActive(false, withOptions = AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation, error = null)
    }
}

// From the microphone's format to the core's. One per engine, so no sample is lost between two buffers.
@OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)
private class Downsampler {
    private val core = AVAudioFormat(AVAudioPCMFormatInt16, sampleRate = SAMPLE_RATE.toDouble(), channels = 1u, interleaved = true)
    private var converter: AVAudioConverter? = null

    fun convert(heard: AVAudioPCMBuffer): ByteArray? {
        val converter = converter?.takeIf { it.inputFormat == heard.format }
            ?: AVAudioConverter(fromFormat = heard.format, toFormat = core).also {
                it.downmix = true
                converter = it
            }
        val room = heard.frameLength.toDouble() * SAMPLE_RATE / heard.format.sampleRate + SAMPLE_RATE / 10
        val converted = AVAudioPCMBuffer(pCMFormat = core, frameCapacity = room.toUInt())
        var given = false
        converter.convertToBuffer(converted, error = null) { _, status ->
            // More comes with the next buffer: the end of a stream would close the converter.
            status?.pointed?.value = if (given) AVAudioConverterInputStatus_NoDataNow else AVAudioConverterInputStatus_HaveData
            heard.takeIf { !given }.also { given = true }
        }
        val samples = converted.int16ChannelData?.get(0) ?: return null
        val size = converted.frameLength.toInt() * BYTES_PER_SAMPLE
        return if (size == 0) null else bytes(NSData.create(bytes = samples, length = size.convert()))
    }
}

// Once the call that cut a recording ends, iOS says whether the app may take the microphone back: the recording then
// goes on by itself, the cut kept. A recording the user paused stays paused.
fun resumeAfterCalls(recording: Recording) {
    watch(AVAudioSessionInterruptionNotification) {
        val may = (it.number(AVAudioSessionInterruptionOptionKey) and AVAudioSessionInterruptionOptionShouldResume) != 0uL
        if (it.interruption() == AVAudioSessionInterruptionTypeEnded && may && recording.state.value is RecorderState.Interrupted) {
            recording.togglePause()
        }
    }
}

private fun watch(name: String?, told: (NSNotification) -> Unit): NSObjectProtocol =
    NSNotificationCenter.defaultCenter.addObserverForName(name, `object` = null, queue = null) { it?.let(told) }

private fun NSNotification.interruption(): ULong? =
    if (userInfo?.containsKey(AVAudioSessionInterruptionTypeKey) == true) number(AVAudioSessionInterruptionTypeKey) else null

private fun NSNotification.number(key: String?): ULong = (userInfo?.get(key) as? NSNumber)?.unsignedLongValue ?: 0uL

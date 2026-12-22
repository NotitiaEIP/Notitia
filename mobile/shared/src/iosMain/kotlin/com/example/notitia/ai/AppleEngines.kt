package com.example.notitia.ai

import com.example.notitia.bridge.data
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import platform.Foundation.NSData

// Apple's models, which only Swift can call: AppleModels.swift holds them. Each function blocks a thread of the core
// until the model is done, takes and returns plain values, and never throws. The name changes with the model.

interface AppleSpeech {
    val name: String

    // 16-bit little-endian at 16 kHz, one channel.
    fun hear(sound: NSData, language: String): AppleHeard
}

interface AppleText {
    val name: String
    val contextTokens: Int
    val replyTokens: Int

    fun write(system: String, prompt: String, replyTokens: Int): AppleWritten
}

interface AppleEmbedding {
    val name: String

    fun embed(texts: List<String>): AppleEmbedded
}

// Unavailable: a model still downloading, or an iPhone that rests it. The work waits and is asked again.
enum class AppleProblem { Unavailable, Failed }

class AppleSegment(val fromMs: Long, val toMs: Long, val text: String)

// One of the two is null in each reply.
class AppleHeard(val segments: List<AppleSegment>?, val problem: AppleProblem?)

class AppleWritten(val text: String?, val problem: AppleProblem?)

class AppleEmbedded(val vectors: List<List<Float>>?, val problem: AppleProblem?)

// The models this iPhone can run now. Offered again whenever one comes or goes: a download that ends, or Apple
// Intelligence turned on in the Settings.
class AppleOffer {
    private val offered = MutableStateFlow<List<Engine>>(emptyList())

    internal val engines: Flow<List<Engine>> = offered.asStateFlow()

    fun offer(speech: AppleSpeech?, text: AppleText?, embedding: AppleEmbedding?) {
        offered.value = listOfNotNull(speech?.let(::Ear), text?.let(::Pen), embedding?.let(::Reader))
    }
}

// The core cuts its windows at 30 seconds, whatever an engine takes (docs/adr/0011-fenetres.md).
private class Ear(private val apple: AppleSpeech) : Engine {
    override val offered = OfferedEngine.Speech(apple.name, remote = false, longest = 30.seconds)

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        val asked = request as? EngineRequest.Transcribe ?: return EngineReply.Failed
        val heard = apple.hear(data(sound), asked.language)
        val segments = heard.segments ?: return heard.problem.reply()
        return EngineReply.Heard(segments.map { Said(it.fromMs.milliseconds, it.toMs.milliseconds, it.text) })
    }
}

private class Pen(private val apple: AppleText) : Engine {
    override val offered = OfferedEngine.Text(apple.name, remote = false, apple.contextTokens, apple.replyTokens)

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        val asked = request as? EngineRequest.Complete ?: return EngineReply.Failed
        val written = apple.write(asked.system, asked.prompt, asked.replyTokens)
        return written.text?.let(EngineReply::Written) ?: written.problem.reply()
    }
}

private class Reader(private val apple: AppleEmbedding) : Engine {
    override val offered = OfferedEngine.Embedding(apple.name, remote = false)

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        val asked = request as? EngineRequest.Embed ?: return EngineReply.Failed
        val embedded = apple.embed(asked.texts)
        return embedded.vectors?.let(EngineReply::Embedded) ?: embedded.problem.reply()
    }
}

private fun AppleProblem?.reply(): EngineReply =
    if (this == AppleProblem.Unavailable) EngineReply.Unavailable else EngineReply.Failed

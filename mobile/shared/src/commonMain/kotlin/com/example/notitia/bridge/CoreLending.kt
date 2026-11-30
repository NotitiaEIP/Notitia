package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.EngineReply
import com.example.notitia.ai.EngineRequest
import com.example.notitia.ai.OfferedEngine
import com.example.notitia.ai.OfferedModel
import kotlinx.serialization.json.JsonArray

// The engines of this app as the core takes them: the offer it reads, and the one callback through which it runs any
// of them, on a thread of its own (core/tests/fixtures/bridge/engines.json). A request this app cannot read, or an
// engine it does not lend, fails: nothing throws back into the core. The models the core runs itself come first, then
// the engines: among those of the phone, the core takes them in that order (models.json).
internal class Lending(
    engines: List<Engine>,
    models: List<OfferedModel> = emptyList(),
    private val unavailable: () -> Unit = {},
) : CoreEngines {
    private val byName = engines.associateBy { it.offered.name }

    val offer: String = JsonArray(
        models.map { CoreJson.encodeToJsonElement(OfferedModel.serializer(), it) } +
            engines.map { CoreJson.encodeToJsonElement(OfferedEngine.serializer(), it.offered) },
    ).toString()

    override fun run(engine: String, request: String, sound: ByteArray): String {
        val (lent, asked) = byName[engine] to readRequest(request)
        val reply = if (lent == null || asked == null) EngineReply.Failed else lent.run(asked, sound)
        if (reply == EngineReply.Unavailable) unavailable()
        return CoreJson.encodeToString(EngineReply.serializer(), reply)
    }
}

private fun readRequest(request: String): EngineRequest? = try {
    CoreJson.decodeFromString<EngineRequest>(request)
} catch (_: IllegalArgumentException) {
    null
}

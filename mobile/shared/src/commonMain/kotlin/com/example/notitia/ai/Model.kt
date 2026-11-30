package com.example.notitia.ai

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// A model the core runs itself, from a file this app was given: whisper.cpp compiled into the core, say. Offered beside
// the engines, and refused by the core, with its reason, when this phone cannot run it (docs/adr/0018-modeles-du-coeur.md).
// model is the path of the file; name changes with it. build changes with each update of the app: a model the core
// refused for taking the app down is tried again after one.
@Serializable
data class OfferedModel(val kind: ModelKind, val name: String, val runtime: String, val model: String, val build: String)

@Serializable
enum class ModelKind {
    @SerialName("speech")
    Speech,

    @SerialName("text")
    Text,

    @SerialName("embedding")
    Embedding,
}

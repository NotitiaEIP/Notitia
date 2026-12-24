package com.example.notitia.bridge

import com.example.notitia.ai.ModelKind
import java.io.File
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals

class CoreModelsTest {
    // As adb leaves the folder in development: the models this app knows, and what else lies there.
    @Test
    fun theModelsOfTheFolderAreOfferedWhisperFirstThenTheLatestModule() {
        val folder = Files.createTempDirectory("models").toFile()
        val files = listOf(
            "ggml-small-q8_0.bin",
            "notitia-proto-20261202-0153-q8_0.gguf",
            "notitia-proto-20261209-1830-q8_0.gguf",
            "Qwen3-1.7B-Q4_K_M.gguf",
            "notitia-proto.gguf.part",
            "notitia-${"x".repeat(57)}.gguf",
        )
        files.forEach { File(folder, it).writeText("model") }
        File(folder, "notitia-folder.gguf").mkdir()
        val offered = modelsIn(folder, "42")
        assertEquals(
            listOf(
                Triple(ModelKind.Speech, "whisper-small-q8_0", "whisper"),
                Triple(ModelKind.Text, "notitia-proto-20261209-1830-q8_0", "llama"),
                Triple(ModelKind.Text, "notitia-proto-20261202-0153-q8_0", "llama"),
            ),
            offered.map { Triple(it.kind, it.name, it.runtime) },
        )
        assertEquals(File(folder, "notitia-proto-20261209-1830-q8_0.gguf").path, offered[1].model)
        folder.deleteRecursively()
    }

    @Test
    fun aPhoneWithoutTheFolderOffersNothing() {
        assertEquals(emptyList(), modelsIn(File("absent"), "42"))
    }
}

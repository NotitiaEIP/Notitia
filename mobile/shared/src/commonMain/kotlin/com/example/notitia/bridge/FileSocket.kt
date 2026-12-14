package com.example.notitia.bridge

import kotlinx.io.IOException
import kotlinx.io.Sink
import kotlinx.io.Source
import kotlinx.io.buffered
import kotlinx.io.files.FileSystem
import kotlinx.io.files.Path

// A file in place of a socket, for the loop of a connection: the core writes a meeting sent into one, and reads a
// meeting received from one (docs/adr/0020-lien-entre-appareils.md, rule 40). As a socket, it never throws: a file that
// fails reads -1 and writes false, and the core ends the connection.
internal class FileSocket private constructor(private val source: Source?, private val sink: Sink?) : LinkSocket {
    override fun read(buffer: ByteArray): Int = try {
        source?.readAtMostTo(buffer) ?: -1
    } catch (_: IOException) {
        -1
    }

    // Flushed at each turn, so a disk full fails the write that filled it, and never a file told written.
    override fun write(bytes: ByteArray): Boolean = try {
        sink?.run {
            write(bytes)
            flush()
        } != null
    } catch (_: IOException) {
        false
    }

    override fun close() {
        try {
            source?.close()
            sink?.close()
        } catch (_: IOException) {
        }
    }

    companion object {
        // null when the file cannot be made or opened.
        fun writing(path: Path, files: FileSystem): FileSocket? = try {
            FileSocket(null, files.sink(path).buffered())
        } catch (_: IOException) {
            null
        }

        fun reading(path: Path, files: FileSystem): FileSocket? = try {
            FileSocket(files.source(path).buffered(), null)
        } catch (_: IOException) {
            null
        }
    }
}

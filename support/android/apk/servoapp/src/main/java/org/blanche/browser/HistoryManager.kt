package org.blanche.browser

import android.content.Context
import android.util.AtomicFile
import android.util.Log
import java.io.DataInputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.DecodeSequenceMode
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.decodeToSequence

/** History is newest first. Older profiles are minimized on their next read or write. */
class HistoryManager(context: Context) {
    private val historyFile = AtomicFile(File(context.filesDir, HISTORY_FILE))

    fun addEntry(url: String, title: String?) = synchronized(historyLock) {
        val now = System.currentTimeMillis()
        val entry = retainedEntry(HistoryEntry(now, url, title), now) ?: return@synchronized
        val history = loadHistory(now) ?: return@synchronized
        if (history.firstOrNull()?.url != entry.url) {
            writeHistory(listOf(entry) + history.take(MAX_ENTRIES - 1))
        }
    }

    val history: List<HistoryEntry>
        get() = synchronized(historyLock) { loadHistory(System.currentTimeMillis()).orEmpty() }

    fun clearHistory(): Boolean = synchronized(historyLock) {
        historyFile.delete()
        try {
            historyFile.openRead().use { false }
        } catch (_: FileNotFoundException) {
            !historyFile.baseFile.exists() && !File(historyFile.baseFile.path + ".bak").exists() &&
                !File(historyFile.baseFile.path + ".new").exists()
        } catch (_: IOException) {
            false
        }
    }

    private fun retainedEntry(entry: HistoryEntry, now: Long): HistoryEntry? {
        if (entry.timestamp !in (now - MAX_AGE_MS)..now) return null
        if (entry.url.length > MAX_URL_LENGTH || ExternalNavigation.webUrl(entry.url) == null) return null
        val address = entry.url.substringBefore('#').substringBefore('?')
        // A page title can repeat the sensitive value removed from a URL.
        val title = if (address != entry.url) null else entry.title?.take(MAX_TITLE_LENGTH)?.trimEnd { it.isHighSurrogate() }
        return HistoryEntry(entry.timestamp, address, title)
    }

    @OptIn(ExperimentalSerializationApi::class)
    private fun loadHistory(now: Long): List<HistoryEntry>? {
        try {
            val entries = mutableListOf<HistoryEntry>()
            var changed = false
            historyFile.openRead().use { input ->
                val length = input.channel.size()
                val truncated = length > MAX_FILE_BYTES
                val bytes = ByteArray(minOf(length, MAX_FILE_BYTES.toLong()).toInt())
                DataInputStream(input).readFully(bytes)
                changed = truncated
                try {
                    val records = Json.decodeToSequence<HistoryEntry>(bytes.inputStream(), DecodeSequenceMode.ARRAY_WRAPPED)
                    for (stored in records) {
                        if (entries.size == MAX_ENTRIES) {
                            changed = true
                            break
                        }
                        val entry = retainedEntry(stored, now)
                        if (entry == null || entry.url != stored.url || entry.title != stored.title) changed = true
                        if (entry != null) entries.add(entry)
                    }
                } catch (invalid: SerializationException) {
                    // A bounded prefix of a large legacy file can end in a partial record.
                    if (!truncated) throw invalid
                }
            }
            if (changed) writeHistory(entries)
            return entries
        } catch (_: FileNotFoundException) {
            return if (historyFile.baseFile.exists() || File(historyFile.baseFile.path + ".bak").exists()) null else emptyList()
        } catch (_: IOException) {
            Log.w(TAG, "Could not read browsing history")
        } catch (_: SerializationException) {
            Log.w(TAG, "Could not decode browsing history")
        }
        return null
    }

    private fun writeHistory(entries: List<HistoryEntry>) {
        try {
            val output = historyFile.startWrite()
            try {
                output.write('['.code)
                var size = 2
                for (entry in entries) {
                    val bytes = Json.encodeToString(entry).toByteArray(Charsets.UTF_8)
                    val separator = if (size > 2) 1 else 0
                    if (bytes.size + separator > MAX_FILE_BYTES - size) break
                    if (separator != 0) output.write(','.code)
                    output.write(bytes)
                    size += bytes.size + separator
                }
                output.write(']'.code)
                historyFile.finishWrite(output)
            } catch (failure: IOException) {
                historyFile.failWrite(output)
                throw failure
            }
        } catch (_: IOException) {
            Log.w(TAG, "Could not save browsing history")
        }
    }

    companion object {
        private const val TAG = "HistoryManager"
        private const val HISTORY_FILE = "history.json"
        private const val MAX_AGE_MS = 30L * 24 * 60 * 60 * 1000
        private const val MAX_ENTRIES = 500
        private const val MAX_URL_LENGTH = 4096
        private const val MAX_TITLE_LENGTH = 256
        private const val MAX_FILE_BYTES = 1024 * 1024
        private val historyLock = Any()
    }
}

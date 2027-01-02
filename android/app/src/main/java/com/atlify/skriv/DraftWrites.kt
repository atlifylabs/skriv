package com.atlify.skriv

import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

/** Serialize edits and clears. A late result must never replace a newer keystroke. */
internal class DraftWrites(private val visible: MutableStateFlow<Map<Long, String>>) {
    private val edits = Channel<Pair<Long, String?>>(Channel.UNLIMITED)

    fun enqueue(id: Long, text: String?) {
        visible.update { it + (id to text.orEmpty()) }
        edits.trySend(id to text)
    }

    suspend fun process(write: (Long, String?) -> String?) {
        for ((id, input) in edits) {
            val merged = write(id, input) ?: continue
            if (merged != input) visible.update { now ->
                if (now[id] == input) now + (id to merged) else now
            }
        }
    }
}

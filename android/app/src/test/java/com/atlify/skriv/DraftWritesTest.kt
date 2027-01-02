package com.atlify.skriv

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Test

class DraftWritesTest {
    @Test fun delayedSaveCannotUndoTypingOrClear() = runBlocking {
        val state = MutableStateFlow(emptyMap<Long, String>())
        val writes = DraftWrites(state)
        val received = mutableListOf<String?>()
        val worker = launch {
            writes.process { _, text ->
                received.add(text)
                if (text == "a") "stale" else text
            }
        }
        writes.enqueue(1, "a")
        writes.enqueue(1, "ab")
        writes.enqueue(2, "another")
        yield()
        assertEquals("ab", state.value[1])
        writes.enqueue(1, "a")
        writes.enqueue(1, null)
        yield()
        assertEquals("", state.value[1])
        assertEquals("another", state.value[2])
        assertEquals(listOf("a", "ab", "another", "a", null), received)
        worker.cancelAndJoin()
    }
}

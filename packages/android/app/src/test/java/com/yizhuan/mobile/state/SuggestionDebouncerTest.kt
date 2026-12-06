package com.yizhuan.mobile.state

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SuggestionDebouncerTest {
    @Test
    fun rapidInputRunsOnlyTheLatestRequest() {
        val scheduled = mutableListOf<Pair<Runnable, Long>>()
        val cancelled = mutableListOf<Runnable>()
        val debouncer = SuggestionDebouncer(
            schedule = { runnable, delay -> scheduled += runnable to delay },
            cancel = { cancelled += it },
        )
        val queries = mutableListOf<String>()

        debouncer.submit { queries += "北" }
        debouncer.submit { queries += "北京" }

        assertEquals(1, cancelled.size)
        assertEquals(listOf(200L, 200L), scheduled.map { it.second })

        scheduled[0].first.run()
        assertTrue(queries.isEmpty())

        scheduled[1].first.run()
        assertEquals(listOf("北京"), queries)
    }

    @Test
    fun cancelPendingDropsTheScheduledRequest() {
        var scheduled: Runnable? = null
        val debouncer = SuggestionDebouncer(
            schedule = { runnable, _ -> scheduled = runnable },
            cancel = {},
        )
        val queries = mutableListOf<String>()

        debouncer.submit { queries += "北京" }
        debouncer.cancelPending()
        scheduled?.run()

        assertTrue(queries.isEmpty())
    }
}

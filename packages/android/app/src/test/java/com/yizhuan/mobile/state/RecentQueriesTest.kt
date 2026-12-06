package com.yizhuan.mobile.state

import org.junit.Assert.assertEquals
import org.junit.Test

class RecentQueriesTest {
    @Test
    fun encodeDecodeKeepsCandidateListsAndDate() {
        val queries = listOf(
            RecentQuery(
                originCandidates = listOf("北京南", "北京北"),
                destinationCandidates = listOf("上海虹桥"),
                date = "2026-12-06",
            ),
            RecentQuery(
                originCandidates = listOf("天津南"),
                destinationCandidates = listOf("杭州东", "杭州"),
            ),
        )

        assertEquals(queries, decodeRecentQueries(encodeRecentQueries(queries)))
    }

    @Test
    fun malformedEntriesAreSkipped() {
        val raw = """
            [
              {"origins":["北京南"],"destinations":["上海虹桥"],"date":"2026-12-06"},
              {"origins":[],"destinations":["杭州东"]},
              {"origins":["天津南"]},
              "not an object"
            ]
        """.trimIndent()

        assertEquals(
            listOf(
                RecentQuery(
                    originCandidates = listOf("北京南"),
                    destinationCandidates = listOf("上海虹桥"),
                    date = "2026-12-06",
                ),
            ),
            decodeRecentQueries(raw),
        )
        assertEquals(emptyList<RecentQuery>(), decodeRecentQueries("not json"))
    }

    @Test
    fun rememberMovesEqualQueryToFrontAndCapsTheList() {
        val first = RecentQuery(listOf("北京南"), listOf("上海虹桥"))
        val second = RecentQuery(listOf("天津南"), listOf("杭州东"))

        assertEquals(
            listOf(second, first),
            rememberRecentQuery(listOf(first), second),
        )
        assertEquals(
            listOf(first, second),
            rememberRecentQuery(listOf(second, first), first),
        )
        assertEquals(
            listOf(second, first),
            rememberRecentQuery(listOf(first), second, limit = 2),
        )
    }

    @Test
    fun labelShowsPrimaryNamesAndDate() {
        assertEquals(
            "北京南 → 上海虹桥 · 2026-12-06",
            RecentQuery(
                originCandidates = listOf("北京南", "北京北"),
                destinationCandidates = listOf("上海虹桥"),
                date = "2026-12-06",
            ).label,
        )
    }
}

package com.yizhuan.mobile.state

import org.junit.Assert.assertEquals
import org.junit.Test

class RecentQueriesTest {
    private val beijing = StationCandidate(
        name = "北京",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 3,
        stations = listOf("北京南", "北京北", "北京朝阳"),
    )

    @Test
    fun encodeDecodeKeepsCandidateMetadataAndDate() {
        val queries = listOf(
            RecentQuery(
                originCandidates = listOf(stationCandidate("北京南"), beijing),
                destinationCandidates = listOf(stationCandidate("上海虹桥")),
                date = "2026-12-06",
            ),
            RecentQuery(
                originCandidates = listOf(stationCandidate("天津南")),
                destinationCandidates = listOf(
                    stationCandidate("杭州东"),
                    stationCandidate("杭州"),
                ),
            ),
        )

        assertEquals(queries, decodeRecentQueries(encodeRecentQueries(queries)))
    }

    @Test
    fun decodesLegacyStringCandidateArraysAsStations() {
        val raw = """
            [
              {"origins":["北京南"],"destinations":["上海虹桥"],"date":"2026-12-06"}
            ]
        """.trimIndent()

        assertEquals(
            listOf(
                RecentQuery(
                    originCandidates = listOf(stationCandidate("北京南")),
                    destinationCandidates = listOf(stationCandidate("上海虹桥")),
                    date = "2026-12-06",
                ),
            ),
            decodeRecentQueries(raw),
        )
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
                    originCandidates = listOf(stationCandidate("北京南")),
                    destinationCandidates = listOf(stationCandidate("上海虹桥")),
                    date = "2026-12-06",
                ),
            ),
            decodeRecentQueries(raw),
        )
        assertEquals(emptyList<RecentQuery>(), decodeRecentQueries("not json"))
    }

    @Test
    fun rememberMovesEqualQueryToFrontAndCapsTheList() {
        val first = RecentQuery(
            listOf(stationCandidate("北京南")),
            listOf(stationCandidate("上海虹桥")),
        )
        val second = RecentQuery(
            listOf(stationCandidate("天津南")),
            listOf(stationCandidate("杭州东")),
        )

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
                originCandidates = listOf(stationCandidate("北京南"), beijing),
                destinationCandidates = listOf(stationCandidate("上海虹桥")),
                date = "2026-12-06",
            ).label,
        )
    }
}

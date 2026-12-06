package com.yizhuan.mobile.state

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchFormTest {
    private val beijing = StationCandidate(
        name = "北京",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 3,
        stations = listOf("北京南", "北京北", "北京朝阳"),
    )

    @Test
    fun addCandidateTrimsAndKeepsOrder() {
        val mutation = addCandidate(
            listOf(stationCandidate("北京南")),
            stationCandidate(" 北京北 "),
        )

        assertNull(mutation.error)
        assertEquals(
            listOf("北京南", "北京北"),
            mutation.candidates.map { it.name },
        )
    }

    @Test
    fun addCandidateRejectsEmptyDuplicateAndFifthName() {
        assertEquals(
            "候选名称不能为空。",
            addStationCandidate(emptyList(), "  ").error,
        )
        assertEquals(
            "“北京南”已在候选中。",
            addStationCandidate(listOf(stationCandidate("北京南")), "北京南").error,
        )
        assertEquals(
            "每侧最多 4 个候选名称。",
            addStationCandidate(
                listOf(
                    stationCandidate("北京南"),
                    stationCandidate("北京北"),
                    stationCandidate("北京"),
                    stationCandidate("天津"),
                ),
                "上海",
            ).error,
        )
    }

    @Test
    fun swapPreservesCandidateOrder() {
        val (origin, destination) = swapCandidates(
            listOf(stationCandidate("北京南"), stationCandidate("北京北")),
            listOf(stationCandidate("上海虹桥"), stationCandidate("上海")),
        )

        assertEquals(
            listOf("上海虹桥", "上海"),
            origin.map { it.name },
        )
        assertEquals(
            listOf("北京南", "北京北"),
            destination.map { it.name },
        )
        assertEquals(
            listOf("北京北"),
            dropCandidate(
                listOf(stationCandidate("北京南"), stationCandidate("北京北")),
                "北京南",
            ).map { it.name },
        )
    }

    @Test
    fun candidateLookupRespectsKind() {
        val candidates = listOf(beijing, stationCandidate("北京南"))

        assertEquals(
            CANDIDATE_KIND_CITY,
            candidateByName(candidates, "北京", CANDIDATE_KIND_CITY)?.kind,
        )
        assertNull(candidateByName(candidates, "北京", CANDIDATE_KIND_STATION))
        assertEquals(
            "北京南",
            candidateByName(candidates, "北京南", CANDIDATE_KIND_STATION)?.name,
        )
    }

    @Test
    fun sendsCandidateArrayOnlyWhenThereAreMultipleNames() {
        assertNull(candidatesForRequest(listOf(stationCandidate("北京南"))))
        assertEquals(
            listOf("北京南", "北京北"),
            candidatesForRequest(
                listOf(stationCandidate("北京南"), stationCandidate("北京北")),
            ),
        )
        assertEquals(
            listOf("北京南", "北京"),
            candidatesForRequest(
                listOf(stationCandidate("北京南"), beijing),
            ),
        )
    }

    @Test
    fun validateCandidatesMirrorsServerRules() {
        assertEquals("请选择出发站。", validateCandidates(emptyList(), "出发站"))
        assertEquals(
            "出发站最多 4 个候选名称。",
            validateCandidates(
                listOf(
                    stationCandidate("a"),
                    stationCandidate("b"),
                    stationCandidate("c"),
                    stationCandidate("d"),
                    stationCandidate("e"),
                ),
                "出发站",
            ),
        )
        assertEquals(
            "目的站存在重复名称。",
            validateCandidates(
                listOf(
                    stationCandidate("上海虹桥"),
                    stationCandidate("上海虹桥"),
                ),
                "目的站",
            ),
        )
        assertNull(
            validateCandidates(
                listOf(stationCandidate("北京南"), beijing),
                "出发站",
            ),
        )
    }

    @Test
    fun cityCandidateKeepsStationMetadataAndCoversStations() {
        val candidates = listOf(stationCandidate("北京南"), beijing)

        assertEquals("北京 · 3 站", candidateLabel(beijing))
        assertEquals("北京南", candidateLabel(stationCandidate("北京南")))
        assertEquals(beijing, cityCovering(candidates, "北京南"))
        assertEquals(
            "已含于北京",
            candidateNote(stationCandidate("北京南"), candidates),
        )
        assertNull(candidateNote(beijing, candidates))
    }

    @Test
    fun addingCityKeepsExistingStationCandidate() {
        val mutation = addCandidate(listOf(stationCandidate("北京南")), beijing)

        assertNull(mutation.error)
        assertEquals(listOf("北京南", "北京"), mutation.candidates.map { it.name })
        assertTrue(mutation.candidates.last().isCity)
    }

    @Test
    fun candidateJsonRoundTripsCityMetadataAndLegacyStrings() {
        val candidates = listOf(stationCandidate("北京南"), beijing)

        assertEquals(
            candidates,
            decodeStationCandidates(encodeStationCandidates(candidates)),
        )
        assertEquals(
            listOf(stationCandidate("北京南"), stationCandidate("上海虹桥")),
            decodeStationCandidates("""["北京南"," 上海虹桥 "]"""),
        )
    }
}

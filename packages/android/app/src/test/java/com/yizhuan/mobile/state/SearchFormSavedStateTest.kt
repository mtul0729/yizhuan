package com.yizhuan.mobile.state

import androidx.lifecycle.SavedStateHandle
import java.util.ArrayList
import org.junit.Assert.assertEquals
import org.junit.Test

class SearchFormSavedStateTest {
    private val beijing = StationCandidate(
        name = "北京",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 3,
        stations = listOf("北京南", "北京北", "北京朝阳"),
    )

    @Test
    fun persistsAndRestoresTheWholeForm() {
        val handle = SavedStateHandle()
        val form = AppUiState(
            originCandidates = listOf(stationCandidate("北京南"), beijing),
            destinationCandidates = listOf(stationCandidate("上海虹桥")),
            date = "2026-12-06",
            minTransferMinutes = 30,
        )

        SearchFormSavedState(handle).persist(form)
        val restored = SearchFormSavedState(handle).restore()

        assertEquals(
            listOf(stationCandidate("北京南"), beijing),
            restored.originCandidates,
        )
        assertEquals(
            listOf(stationCandidate("上海虹桥")),
            restored.destinationCandidates,
        )
        assertEquals("2026-12-06", restored.date)
        assertEquals(30, restored.minTransferMinutes)
        assertEquals(
            ArrayList(listOf("北京南", "北京")),
            handle.get<ArrayList<String>>("origin-candidates"),
        )
    }

    @Test
    fun restoresLegacyStringCandidatesAsStations() {
        val handle = SavedStateHandle().apply {
            this["origin-candidates"] = ArrayList(listOf("北京南", "北京北"))
            this["destination-candidates"] = ArrayList(listOf("上海虹桥"))
        }

        val restored = SearchFormSavedState(handle).restore()

        assertEquals(
            listOf(stationCandidate("北京南"), stationCandidate("北京北")),
            restored.originCandidates,
        )
        assertEquals(
            listOf(stationCandidate("上海虹桥")),
            restored.destinationCandidates,
        )
    }

    @Test
    fun malformedMetadataFallsBackToLegacyNames() {
        val handle = SavedStateHandle().apply {
            this["origin-candidates"] = ArrayList(listOf("北京南"))
            this["origin-candidates-v2"] = "not json"
        }

        val restored = SearchFormSavedState(handle).restore()

        assertEquals(listOf(stationCandidate("北京南")), restored.originCandidates)
    }

    @Test
    fun restoreClampsAndDeduplicatesCandidates() {
        val handle = SavedStateHandle()
        val form = AppUiState(
            originCandidates = listOf(
                stationCandidate("北京南"),
                stationCandidate(" 北京南 "),
                stationCandidate("北京北"),
                stationCandidate("北京"),
                stationCandidate("天津"),
            ),
            destinationCandidates = listOf(stationCandidate("上海虹桥")),
            minTransferMinutes = 0,
        )

        SearchFormSavedState(handle).persist(form)
        val restored = SearchFormSavedState(handle).restore()

        assertEquals(
            listOf("北京南", "北京北", "北京", "天津"),
            restored.originCandidates.map { it.name },
        )
        assertEquals(5, restored.minTransferMinutes)
    }
}

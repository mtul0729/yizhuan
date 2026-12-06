package com.yizhuan.mobile.state

import androidx.lifecycle.SavedStateHandle
import java.util.ArrayList

internal data class RestoredSearchForm(
    val originCandidates: List<StationCandidate> = emptyList(),
    val destinationCandidates: List<StationCandidate> = emptyList(),
    val date: String = "",
    val searchParameters: SearchParameters = SearchParameters(),
)

internal class SearchFormSavedState(private val handle: SavedStateHandle) {
    fun restore(): RestoredSearchForm = RestoredSearchForm(
        originCandidates = restoreCandidates(
            KEY_ORIGIN_CANDIDATES_V2,
            KEY_ORIGIN_CANDIDATES,
        ),
        destinationCandidates = restoreCandidates(
            KEY_DESTINATION_CANDIDATES_V2,
            KEY_DESTINATION_CANDIDATES,
        ),
        date = handle[KEY_TRAVEL_DATE] ?: "",
        searchParameters = restoreSearchParameters(),
    )

    fun persist(state: AppUiState) {
        handle[KEY_ORIGIN_CANDIDATES] =
            ArrayList(state.originCandidates.map { it.name })
        handle[KEY_DESTINATION_CANDIDATES] =
            ArrayList(state.destinationCandidates.map { it.name })
        handle[KEY_ORIGIN_CANDIDATES_V2] =
            encodeStationCandidates(state.originCandidates)
        handle[KEY_DESTINATION_CANDIDATES_V2] =
            encodeStationCandidates(state.destinationCandidates)
        handle[KEY_TRAVEL_DATE] = state.date
        handle[KEY_SEARCH_PARAMETERS] = state.searchParameters.persistenceJson()
        handle[KEY_MIN_TRANSFER] = state.searchParameters.minTransferMinutes
    }

    private fun restoreSearchParameters(): SearchParameters {
        val raw = handle.get<String>(KEY_SEARCH_PARAMETERS)
        if (!raw.isNullOrBlank()) {
            return SearchParameters.fromPersistenceJson(raw)
        }
        val legacy = handle.get<Int>(KEY_MIN_TRANSFER) ?: return SearchParameters()
        return SearchParameters(
            minTransferMinutes = legacy.coerceIn(5, 240),
        )
    }

    private fun restoreCandidates(
        metadataKey: String,
        legacyKey: String,
    ): List<StationCandidate> {
        val raw = handle.get<String>(metadataKey)
        if (raw != null) {
            val decoded = decodeStationCandidates(raw)
            if (decoded.isNotEmpty() || raw.trim() == "[]") return decoded
        }
        return handle.get<ArrayList<String>>(legacyKey)
            ?.map(::stationCandidate)
            ?.filter { it.name.isNotEmpty() }
            ?.distinctBy { it.name }
            ?.take(MAX_CANDIDATE_NAMES)
            .orEmpty()
    }

    private companion object {
        const val KEY_ORIGIN_CANDIDATES = "origin-candidates"
        const val KEY_DESTINATION_CANDIDATES = "destination-candidates"
        const val KEY_ORIGIN_CANDIDATES_V2 = "origin-candidates-v2"
        const val KEY_DESTINATION_CANDIDATES_V2 = "destination-candidates-v2"
        const val KEY_TRAVEL_DATE = "travel-date"
        const val KEY_MIN_TRANSFER = "min-transfer-minutes"
        const val KEY_SEARCH_PARAMETERS = "search-parameters-v1"
    }
}

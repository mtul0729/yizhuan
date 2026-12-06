package com.yizhuan.mobile.state

import androidx.lifecycle.SavedStateHandle
import java.util.ArrayList

internal data class RestoredSearchForm(
    val originCandidates: List<String> = emptyList(),
    val destinationCandidates: List<String> = emptyList(),
    val date: String = "",
    val minTransferMinutes: Int = 15,
)

internal class SearchFormSavedState(private val handle: SavedStateHandle) {
    fun restore(): RestoredSearchForm = RestoredSearchForm(
        originCandidates = restoreCandidates(KEY_ORIGIN_CANDIDATES),
        destinationCandidates = restoreCandidates(KEY_DESTINATION_CANDIDATES),
        date = handle[KEY_TRAVEL_DATE] ?: "",
        minTransferMinutes = (
            handle.get<Int>(KEY_MIN_TRANSFER) ?: DEFAULT_MIN_TRANSFER
            ).coerceIn(5, 240),
    )

    fun persist(state: AppUiState) {
        handle[KEY_ORIGIN_CANDIDATES] = ArrayList(state.originCandidates)
        handle[KEY_DESTINATION_CANDIDATES] = ArrayList(state.destinationCandidates)
        handle[KEY_TRAVEL_DATE] = state.date
        handle[KEY_MIN_TRANSFER] = state.minTransferMinutes
    }

    private fun restoreCandidates(key: String): List<String> =
        handle.get<ArrayList<String>>(key)
            ?.map(String::trim)
            ?.filter(String::isNotEmpty)
            ?.distinct()
            ?.take(MAX_CANDIDATE_NAMES)
            .orEmpty()

    private companion object {
        const val KEY_ORIGIN_CANDIDATES = "origin-candidates"
        const val KEY_DESTINATION_CANDIDATES = "destination-candidates"
        const val KEY_TRAVEL_DATE = "travel-date"
        const val KEY_MIN_TRANSFER = "min-transfer-minutes"
        const val DEFAULT_MIN_TRANSFER = 15
    }
}

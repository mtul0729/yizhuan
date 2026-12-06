package com.yizhuan.mobile.state

import android.content.SharedPreferences

internal class SearchFormStore(private val prefs: SharedPreferences) {
    fun searchParameters(): SearchParameters? {
        val raw = prefs.getString(KEY_SEARCH_PARAMETERS, null) ?: return null
        return SearchParameters.fromPersistenceJson(raw)
    }

    fun saveSearchParameters(parameters: SearchParameters) {
        prefs.edit()
            .putString(KEY_SEARCH_PARAMETERS, parameters.persistenceJson())
            .apply()
    }

    fun recentStations(): List<String> =
        prefs.getString(KEY_RECENT_STATIONS, "")
            .orEmpty()
            .split('\n')
            .map(String::trim)
            .filter(String::isNotEmpty)
            .distinct()
            .take(MAX_RECENT_STATIONS)

    fun rememberStation(station: String): List<String> {
        val recent = (listOf(station) + recentStations())
            .distinct()
            .take(MAX_RECENT_STATIONS)
        prefs.edit()
            .putString(KEY_RECENT_STATIONS, recent.joinToString("\n"))
            .apply()
        return recent
    }

    fun recentQueries(): List<RecentQuery> =
        decodeRecentQueries(prefs.getString(KEY_RECENT_QUERIES, "").orEmpty())

    fun saveRecentQueries(queries: List<RecentQuery>) {
        prefs.edit()
            .putString(KEY_RECENT_QUERIES, encodeRecentQueries(queries))
            .apply()
    }

    private companion object {
        const val KEY_SEARCH_PARAMETERS = "search-parameters-v1"
        const val KEY_RECENT_STATIONS = "recent-stations"
        const val KEY_RECENT_QUERIES = "recent-queries"
        const val MAX_RECENT_STATIONS = 6
    }
}

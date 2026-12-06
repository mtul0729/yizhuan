package com.yizhuan.mobile.state

import org.json.JSONArray
import org.json.JSONObject

const val MAX_RECENT_QUERIES = 5

data class RecentQuery(
    val originCandidates: List<StationCandidate>,
    val destinationCandidates: List<StationCandidate>,
    val date: String = "",
) {
    val from: String get() = originCandidates.firstOrNull()?.name.orEmpty()
    val to: String get() = destinationCandidates.firstOrNull()?.name.orEmpty()
    val label: String
        get() = buildString {
            append(from.ifBlank { "？" })
            append(" → ")
            append(to.ifBlank { "？" })
            if (date.isNotBlank()) {
                append(" · ")
                append(date)
            }
        }
}

fun rememberRecentQuery(
    queries: List<RecentQuery>,
    query: RecentQuery,
    limit: Int = MAX_RECENT_QUERIES,
): List<RecentQuery> = (listOf(query) + queries.filterNot { it.sameAs(query) }).take(limit)

fun encodeRecentQueries(queries: List<RecentQuery>): String {
    val array = JSONArray()
    queries.forEach { query ->
        array.put(
            JSONObject().apply {
                put("origins", stationCandidatesJsonArray(query.originCandidates))
                put(
                    "destinations",
                    stationCandidatesJsonArray(query.destinationCandidates),
                )
                put("date", query.date)
            },
        )
    }
    return array.toString()
}

fun decodeRecentQueries(raw: String): List<RecentQuery> {
    if (raw.isBlank()) return emptyList()
    return runCatching {
        val array = JSONArray(raw)
        buildList {
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: continue
                val origins =
                    item.optJSONArray("origins")?.toStationCandidates().orEmpty()
                val destinations =
                    item.optJSONArray("destinations")?.toStationCandidates().orEmpty()
                if (origins.isEmpty() || destinations.isEmpty()) continue
                add(RecentQuery(origins, destinations, item.optString("date")))
            }
        }.take(MAX_RECENT_QUERIES)
    }.getOrDefault(emptyList())
}

private fun RecentQuery.sameAs(other: RecentQuery): Boolean =
    originCandidates == other.originCandidates &&
        destinationCandidates == other.destinationCandidates &&
        date == other.date

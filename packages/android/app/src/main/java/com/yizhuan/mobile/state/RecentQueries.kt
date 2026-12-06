package com.yizhuan.mobile.state

import org.json.JSONArray
import org.json.JSONObject

const val MAX_RECENT_QUERIES = 5

data class RecentQuery(
    val originCandidates: List<String>,
    val destinationCandidates: List<String>,
    val date: String = "",
) {
    val from: String get() = originCandidates.firstOrNull().orEmpty()
    val to: String get() = destinationCandidates.firstOrNull().orEmpty()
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
                put("origins", JSONArray(query.originCandidates))
                put("destinations", JSONArray(query.destinationCandidates))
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
                val origins = item.optJSONArray("origins")?.toStringList().orEmpty()
                val destinations =
                    item.optJSONArray("destinations")?.toStringList().orEmpty()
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

private fun JSONArray.toStringList(): List<String> =
    (0 until length()).mapNotNull { index ->
        optString(index).trim().takeIf(String::isNotEmpty)
    }

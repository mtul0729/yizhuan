package com.yizhuan.mobile.data

import org.json.JSONArray

data class StationSuggestion(
    val name: String,
    val kind: String,
    val stationCount: Int,
    val stations: List<String>,
) {
    val isCity: Boolean get() = kind == "city"
}

fun parseStationSuggestions(raw: String): List<StationSuggestion> {
    val array = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
    return buildList {
        for (index in 0 until array.length()) {
            val item = array.optJSONObject(index) ?: continue
            val name = item.optString("name").trim()
            if (name.isEmpty()) continue
            val stations = item.optJSONArray("stations")
            add(
                StationSuggestion(
                    name = name,
                    kind = item.optString("kind", "station"),
                    stationCount = item.optInt(
                        "stationCount",
                        stations?.length() ?: 1,
                    ),
                    stations = stations?.toStringList().orEmpty(),
                ),
            )
        }
    }
}

/**
 * 返回要查询的文本；输入法仍在拼写时返回 null，避免拿拼音片段做联想。
 */
fun stationQuery(text: String, composing: Boolean): String? {
    if (composing) return null
    return text.trim()
}

private fun JSONArray.toStringList(): List<String> = buildList {
    for (index in 0 until length()) {
        optString(index).trim().takeIf { it.isNotEmpty() }?.let(::add)
    }
}

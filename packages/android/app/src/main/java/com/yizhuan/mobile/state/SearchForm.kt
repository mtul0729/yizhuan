package com.yizhuan.mobile.state

import org.json.JSONArray
import org.json.JSONObject

const val MAX_CANDIDATE_NAMES = 4
const val CANDIDATE_KIND_STATION = "station"
const val CANDIDATE_KIND_CITY = "city"

data class StationCandidate(
    val name: String,
    val kind: String = CANDIDATE_KIND_STATION,
    val stationCount: Int = 1,
    val stations: List<String> = emptyList(),
) {
    val isCity: Boolean get() = kind == CANDIDATE_KIND_CITY

    fun covers(station: String): Boolean =
        isCity && station in stations
}

data class CandidateMutation(
    val candidates: List<StationCandidate>,
    val error: String? = null,
)

fun stationCandidate(name: String): StationCandidate =
    StationCandidate(name = name.trim())

fun normalizeCandidate(candidate: StationCandidate): StationCandidate? {
    val name = candidate.name.trim()
    if (name.isEmpty()) return null
    val isCity = candidate.kind == CANDIDATE_KIND_CITY
    val stations = candidate.stations
        .map(String::trim)
        .filter(String::isNotEmpty)
        .distinct()
    return StationCandidate(
        name = name,
        kind = if (isCity) CANDIDATE_KIND_CITY else CANDIDATE_KIND_STATION,
        stationCount = if (isCity) {
            maxOf(candidate.stationCount, stations.size, 1)
        } else {
            1
        },
        stations = if (isCity) stations else emptyList(),
    )
}

fun addCandidate(
    candidates: List<StationCandidate>,
    candidate: StationCandidate,
): CandidateMutation {
    val normalized = normalizeCandidate(candidate)
    if (normalized == null) {
        return CandidateMutation(candidates, "候选名称不能为空。")
    }
    if (candidates.any { it.name == normalized.name }) {
        return CandidateMutation(
            candidates,
            "“${normalized.name}”已在候选中。",
        )
    }
    if (candidates.size >= MAX_CANDIDATE_NAMES) {
        return CandidateMutation(
            candidates,
            "每侧最多 $MAX_CANDIDATE_NAMES 个候选名称。",
        )
    }
    return CandidateMutation(candidates + normalized)
}

fun addStationCandidate(
    candidates: List<StationCandidate>,
    name: String,
): CandidateMutation = addCandidate(candidates, stationCandidate(name))

fun dropCandidate(
    candidates: List<StationCandidate>,
    name: String,
): List<StationCandidate> = candidates.filterNot { it.name == name }

fun swapCandidates(
    origins: List<StationCandidate>,
    destinations: List<StationCandidate>,
): Pair<List<StationCandidate>, List<StationCandidate>> = destinations to origins

fun candidatesForRequest(candidates: List<StationCandidate>): List<String>? =
    candidates.takeIf { it.size > 1 }?.map { it.name }

fun validateCandidates(candidates: List<StationCandidate>, side: String): String? {
    if (candidates.isEmpty()) return "请选择${side}。"
    if (candidates.size > MAX_CANDIDATE_NAMES) {
        return "${side}最多 $MAX_CANDIDATE_NAMES 个候选名称。"
    }
    if (candidates.any { it.name.isBlank() }) return "${side}存在空名称。"
    if (candidates.map { it.name }.distinct().size != candidates.size) {
        return "${side}存在重复名称。"
    }
    return null
}

fun candidateByName(
    candidates: List<StationCandidate>,
    name: String,
    kind: String? = null,
): StationCandidate? = candidates.firstOrNull {
    it.name == name && (kind == null || it.kind == kind)
}

fun cityCovering(
    candidates: List<StationCandidate>,
    station: String,
): StationCandidate? = candidates.firstOrNull { it.covers(station) }

fun candidateLabel(candidate: StationCandidate): String =
    if (candidate.isCity) {
        "${candidate.name} · ${candidate.stationCount} 站"
    } else {
        candidate.name
    }

fun candidateNote(
    candidate: StationCandidate,
    candidates: List<StationCandidate>,
): String? {
    if (candidate.isCity) return null
    val city = cityCovering(candidates, candidate.name) ?: return null
    return "已含于${city.name}"
}

fun encodeStationCandidates(candidates: List<StationCandidate>): String =
    stationCandidatesJsonArray(candidates).toString()

internal fun stationCandidatesJsonArray(
    candidates: List<StationCandidate>,
): JSONArray = JSONArray().apply {
    candidates.forEach { put(candidateToJson(it)) }
}

fun decodeStationCandidates(raw: String): List<StationCandidate> {
    if (raw.isBlank()) return emptyList()
    return runCatching {
        JSONArray(raw).toStationCandidates()
    }.getOrDefault(emptyList())
}

internal fun JSONArray.toStationCandidates(): List<StationCandidate> = buildList {
    for (index in 0 until length()) {
        val candidate = when (val item = opt(index)) {
            is String -> stationCandidate(item)
            is JSONObject -> candidateFromJson(item)
            else -> null
        } ?: continue
        add(candidate)
    }
}.mapNotNull(::normalizeCandidate)
    .distinctBy { it.name }
    .take(MAX_CANDIDATE_NAMES)

private fun candidateToJson(candidate: StationCandidate): JSONObject =
    JSONObject().apply {
        put("name", candidate.name)
        put("kind", candidate.kind)
        put("stationCount", candidate.stationCount)
        put(
            "stations",
            JSONArray().apply {
                candidate.stations.forEach { put(it) }
            },
        )
    }

private fun candidateFromJson(item: JSONObject): StationCandidate? {
    val name = item.optString("name").trim()
    if (name.isEmpty()) return null
    val stations = item.optJSONArray("stations")
    return StationCandidate(
        name = name,
        kind = item.optString("kind", CANDIDATE_KIND_STATION),
        stationCount = item.optInt("stationCount", 1),
        stations = stations?.toStringList().orEmpty(),
    )
}

private fun JSONArray.toStringList(): List<String> = buildList {
    for (index in 0 until length()) {
        optString(index).trim().takeIf(String::isNotEmpty)?.let(::add)
    }
}

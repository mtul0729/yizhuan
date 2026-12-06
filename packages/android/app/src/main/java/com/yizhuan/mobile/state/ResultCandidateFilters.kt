package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.actualRoute

data class CandidateFilterOption(
    val candidate: StationCandidate,
    val count: Int,
) {
    val key: String get() = candidateFilterKey(candidate)
}

fun candidateFilterKey(candidate: StationCandidate): String =
    candidate.kind + "\u0000" + candidate.name

fun matchesCandidate(candidate: StationCandidate, station: String): Boolean {
    if (station.isBlank()) return false
    return if (candidate.isCity && candidate.stations.isNotEmpty()) {
        station in candidate.stations
    } else {
        station == candidate.name
    }
}

fun candidateFilterOptions(
    views: List<JourneyViewDto>,
    candidates: List<StationCandidate>,
): List<CandidateFilterOption> = candidates.map { candidate ->
    CandidateFilterOption(
        candidate = candidate,
        count = views.count { view ->
            matchesCandidate(candidate, actualRoute(view).fromStation)
        },
    )
}

fun destinationCandidateFilterOptions(
    views: List<JourneyViewDto>,
    candidates: List<StationCandidate>,
): List<CandidateFilterOption> = candidates.map { candidate ->
    CandidateFilterOption(
        candidate = candidate,
        count = views.count { view ->
            matchesCandidate(candidate, actualRoute(view).toStation)
        },
    )
}

fun filterResultJourneys(
    views: List<JourneyViewDto>,
    originCandidate: StationCandidate?,
    destinationCandidate: StationCandidate?,
    originStation: String?,
    destinationStation: String?,
): List<JourneyViewDto> = views.filter { view ->
    val route = actualRoute(view)
    (originCandidate == null || matchesCandidate(originCandidate, route.fromStation)) &&
        (
            destinationCandidate == null ||
                matchesCandidate(destinationCandidate, route.toStation)
            ) &&
        (originStation.isNullOrBlank() || route.fromStation == originStation) &&
        (destinationStation.isNullOrBlank() || route.toStation == destinationStation)
}

fun candidateDisplayName(candidate: StationCandidate): String =
    if (candidate.isCity) {
        "${candidate.name}（${candidate.stationCount} 站）"
    } else {
        candidate.name
    }

fun compactCandidateSummary(
    candidates: List<StationCandidate>,
    fallback: String = "",
): String {
    if (candidates.isEmpty()) return fallback
    val labels = candidates.map(::candidateDisplayName)
    return if (labels.size <= 2) {
        labels.joinToString("、")
    } else {
        labels.take(2).joinToString("、") + " 等 ${labels.size} 个"
    }
}

fun queryCandidateSummary(
    originCandidates: List<StationCandidate>,
    destinationCandidates: List<StationCandidate>,
    fallbackOrigin: String = "",
    fallbackDestination: String = "",
): String {
    val origin = compactCandidateSummary(originCandidates, fallbackOrigin)
    val destination = compactCandidateSummary(
        destinationCandidates,
        fallbackDestination,
    )
    val route = listOf(origin, destination)
        .filter(String::isNotBlank)
        .joinToString(" → ")
    return route.takeIf(String::isNotBlank)?.let { "查询：$it" }.orEmpty()
}

fun searchedCandidateSummary(
    originCandidates: List<StationCandidate>,
    destinationCandidates: List<StationCandidate>,
): String = "已搜索 ${originCandidates.size} 个出发候选、" +
    "${destinationCandidates.size} 个到达候选。"

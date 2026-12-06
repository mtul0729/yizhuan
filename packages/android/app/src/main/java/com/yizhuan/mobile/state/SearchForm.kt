package com.yizhuan.mobile.state

const val MAX_CANDIDATE_NAMES = 4

data class CandidateMutation(
    val candidates: List<String>,
    val error: String? = null,
)

fun addCandidate(candidates: List<String>, name: String): CandidateMutation {
    val candidate = name.trim()
    if (candidate.isEmpty()) {
        return CandidateMutation(candidates, "候选名称不能为空。")
    }
    if (candidates.any { it == candidate }) {
        return CandidateMutation(candidates, "“$candidate”已在候选中。")
    }
    if (candidates.size >= MAX_CANDIDATE_NAMES) {
        return CandidateMutation(
            candidates,
            "每侧最多 $MAX_CANDIDATE_NAMES 个候选名称。",
        )
    }
    return CandidateMutation(candidates + candidate)
}

fun dropCandidate(candidates: List<String>, name: String): List<String> =
    candidates.filterNot { it == name }

fun swapCandidates(
    origins: List<String>,
    destinations: List<String>,
): Pair<List<String>, List<String>> = destinations to origins

fun candidatesForRequest(candidates: List<String>): List<String>? =
    candidates.takeIf { it.size > 1 }

fun validateCandidates(candidates: List<String>, side: String): String? {
    if (candidates.isEmpty()) return "请选择${side}。"
    if (candidates.size > MAX_CANDIDATE_NAMES) {
        return "${side}最多 $MAX_CANDIDATE_NAMES 个候选名称。"
    }
    if (candidates.any { it.isBlank() }) return "${side}存在空名称。"
    if (candidates.distinct().size != candidates.size) return "${side}存在重复名称。"
    return null
}

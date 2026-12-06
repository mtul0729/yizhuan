package com.yizhuan.mobile.state

import org.json.JSONArray
import org.json.JSONObject

enum class SearchModeOption {
    Normal,
    Multi,
    Split,
}

const val PRODUCT_MAX_TRANSFERS = 3
const val DEFAULT_ALLOWED_TYPES = "GDCSTKZNVY"

val TRAIN_TYPE_OPTIONS: List<Pair<Char, String>> = listOf(
    'G' to "高铁",
    'D' to "动车",
    'C' to "城际",
    'S' to "市域",
    'T' to "特快",
    'K' to "快速",
    'Z' to "直达",
    'N' to "管内",
    'V' to "旅游",
    'Y' to "临时",
)

/**
 * Android 端可调的搜索参数。字段直接对应 `SearchRequest` 的 JSON 名称，
 * 不把引擎内部参数（快照保留、城市索引等）暴露给用户。
 */
data class SearchParameters(
    val mode: SearchModeOption = SearchModeOption.Normal,
    val maxTransfers: Int = PRODUCT_MAX_TRANSFERS,
    val minTransferMinutes: Int = 15,
    val resultLimit: Int = 20,
    val allowedTypes: String = DEFAULT_ALLOWED_TYPES,
    val bannedTrainNumbers: String = "",
    val earliestDeparture: Int = 0,
    val latestDeparture: Int = 1439,
    val earliestArrival: Int = 0,
    val latestArrival: Int = 1439,
    val arrivalSameDay: Boolean = false,
    val arrivalNextDay: Boolean = false,
    val anyDepartureTime: Boolean = false,
    val includeSameCityAtOrigin: Boolean = false,
    val includeSameCityAtDestination: Boolean = false,
    val transferStations: String = "",
    val mustPassStations: String = "",
    val restrictTransfersToStations: Boolean = false,
    val excludeNoHardSeat: Boolean = false,
    val excludeAllSoftSleeper: Boolean = false,
    val allowOvernightTransfer: Boolean = false,
) {
    fun validationError(): String? {
        if (maxTransfers !in 0..PRODUCT_MAX_TRANSFERS) {
            return "最多中转需要在 0–$PRODUCT_MAX_TRANSFERS 次之间。"
        }
        if (minTransferMinutes !in 0..240) {
            return "最小换乘时间需要在 0–240 分钟之间。"
        }
        if (resultLimit !in 1..200) {
            return "结果条数需要在 1–200 之间。"
        }
        if (allowedTypes.isBlank()) {
            return "至少保留一种车型。"
        }
        if (!anyDepartureTime && latestDeparture < earliestDeparture) {
            return "最晚出发不能早于最早出发。"
        }
        if (latestArrival < earliestArrival) {
            return "最晚到达不能早于最早到达。"
        }
        if (arrivalSameDay && arrivalNextDay) {
            return "到达日期不能同时选择当天和次日。"
        }
        if (restrictTransfersToStations && splitSearchList(transferStations).isEmpty()) {
            return "启用“只在指定站换乘”时，至少要填写一个换乘站。"
        }
        return null
    }

    fun optionsJson(): String = JSONObject().apply {
        put("maxTransfers", maxTransfers)
        put("minTransferMinutes", minTransferMinutes)
        put("resultLimit", resultLimit)
        put("allowedTypes", JSONArray(allowedTypes.map(Char::toString)))
        put("bannedTrainNumbers", JSONArray(splitSearchList(bannedTrainNumbers)))
        put("earliestDeparture", earliestDeparture)
        put("latestDeparture", latestDeparture)
        put("earliestArrival", earliestArrival)
        put("latestArrival", latestArrival)
        put("arrivalMustBeSameDay", arrivalSameDay)
        put("arrivalMustBeNextDay", arrivalNextDay)
        put("anyDepartureTime", anyDepartureTime)
        put("includeSameCityAtOrigin", includeSameCityAtOrigin)
        put("includeSameCityAtDestination", includeSameCityAtDestination)
        put("transferStations", JSONArray(splitSearchList(transferStations)))
        put("mustPassStations", JSONArray(splitSearchList(mustPassStations)))
        put("restrictTransfersToStations", restrictTransfersToStations)
        put("excludeNoHardSeat", excludeNoHardSeat)
        put("excludeAllSoftSleeper", excludeAllSoftSleeper)
        put("allowOvernightTransfer", allowOvernightTransfer)
    }.toString()

    fun persistenceJson(): String = JSONObject().apply {
        put("mode", mode.name)
        put("maxTransfers", maxTransfers)
        put("minTransferMinutes", minTransferMinutes)
        put("resultLimit", resultLimit)
        put("allowedTypes", allowedTypes)
        put("bannedTrainNumbers", bannedTrainNumbers)
        put("earliestDeparture", earliestDeparture)
        put("latestDeparture", latestDeparture)
        put("earliestArrival", earliestArrival)
        put("latestArrival", latestArrival)
        put("arrivalSameDay", arrivalSameDay)
        put("arrivalNextDay", arrivalNextDay)
        put("anyDepartureTime", anyDepartureTime)
        put("includeSameCityAtOrigin", includeSameCityAtOrigin)
        put("includeSameCityAtDestination", includeSameCityAtDestination)
        put("transferStations", transferStations)
        put("mustPassStations", mustPassStations)
        put("restrictTransfersToStations", restrictTransfersToStations)
        put("excludeNoHardSeat", excludeNoHardSeat)
        put("excludeAllSoftSleeper", excludeAllSoftSleeper)
        put("allowOvernightTransfer", allowOvernightTransfer)
    }.toString()

    companion object {
        fun fromPersistenceJson(raw: String?): SearchParameters {
            val source = raw?.takeIf { it.isNotBlank() } ?: return SearchParameters()
            val json = runCatching { JSONObject(source) }.getOrNull()
                ?: return SearchParameters()
            val defaults = SearchParameters()
            return SearchParameters(
                mode = SearchModeOption.entries
                    .firstOrNull { it.name == json.optString("mode") }
                    ?: defaults.mode,
                maxTransfers = json.optInt("maxTransfers", defaults.maxTransfers)
                    .coerceIn(0, PRODUCT_MAX_TRANSFERS),
                minTransferMinutes = json.optInt(
                    "minTransferMinutes",
                    defaults.minTransferMinutes,
                ).coerceIn(0, 240),
                resultLimit = json.optInt("resultLimit", defaults.resultLimit)
                    .coerceIn(1, 200),
                allowedTypes = normalizeAllowedTypes(
                    json.optString("allowedTypes", defaults.allowedTypes),
                ),
                bannedTrainNumbers = json.optString("bannedTrainNumbers", ""),
                earliestDeparture = json.optInt(
                    "earliestDeparture",
                    defaults.earliestDeparture,
                ).coerceIn(0, 1439),
                latestDeparture = json.optInt(
                    "latestDeparture",
                    defaults.latestDeparture,
                ).coerceIn(0, 1439),
                earliestArrival = json.optInt(
                    "earliestArrival",
                    defaults.earliestArrival,
                ).coerceIn(0, 1439),
                latestArrival = json.optInt(
                    "latestArrival",
                    defaults.latestArrival,
                ).coerceIn(0, 1439),
                arrivalSameDay = json.optBoolean("arrivalSameDay", false),
                arrivalNextDay = json.optBoolean("arrivalNextDay", false),
                anyDepartureTime = json.optBoolean("anyDepartureTime", false),
                includeSameCityAtOrigin = json.optBoolean(
                    "includeSameCityAtOrigin",
                    false,
                ),
                includeSameCityAtDestination = json.optBoolean(
                    "includeSameCityAtDestination",
                    false,
                ),
                transferStations = json.optString("transferStations", ""),
                mustPassStations = json.optString("mustPassStations", ""),
                restrictTransfersToStations = json.optBoolean(
                    "restrictTransfersToStations",
                    false,
                ),
                excludeNoHardSeat = json.optBoolean("excludeNoHardSeat", false),
                excludeAllSoftSleeper = json.optBoolean(
                    "excludeAllSoftSleeper",
                    false,
                ),
                allowOvernightTransfer = json.optBoolean(
                    "allowOvernightTransfer",
                    false,
                ),
            ).normalized()
        }

        fun normalizeAllowedTypes(value: String): String {
            val selected = value.uppercase().filter { it in DEFAULT_ALLOWED_TYPES }.toSet()
            val normalized = DEFAULT_ALLOWED_TYPES.filter { it in selected }
            return normalized.ifEmpty { DEFAULT_ALLOWED_TYPES }
        }
    }

    private fun normalized(): SearchParameters = copy(
        allowedTypes = normalizeAllowedTypes(allowedTypes),
        arrivalNextDay = arrivalNextDay && !arrivalSameDay,
    )
}

fun splitSearchList(value: String): List<String> =
    value.split(',', '，', '、', ';', '；', '\n', '\r', '\t', ' ')
        .map(String::trim)
        .filter(String::isNotEmpty)
        .distinct()

fun minutesToClock(minutes: Int): String {
    val clamped = minutes.coerceIn(0, 1439)
    return "%02d:%02d".format(clamped / 60, clamped % 60)
}

fun clockToMinutes(value: String): Int? {
    val parts = value.trim().split(':')
    if (parts.size != 2) return null
    val hour = parts[0].toIntOrNull() ?: return null
    val minute = parts[1].toIntOrNull() ?: return null
    if (hour !in 0..23 || minute !in 0..59) return null
    return hour * 60 + minute
}

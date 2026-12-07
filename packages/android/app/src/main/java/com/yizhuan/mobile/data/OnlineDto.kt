package com.yizhuan.mobile.data

import org.json.JSONArray
import org.json.JSONObject

data class OnlineEnhancementDto(
    val train: String,
    val date: String,
    val fetchedAt: String,
    val availability: OnlineAvailabilityDto,
    val punctuality: OnlinePunctualityDto,
    val warnings: List<String>,
) {
    companion object {
        fun parse(rawJson: String): OnlineEnhancementDto {
            val body = JSONObject(rawJson)
            return OnlineEnhancementDto(
                train = body.optString("train"),
                date = body.optString("date"),
                fetchedAt = body.optString("fetchedAt"),
                availability = parseAvailability(
                    body.optJSONObject("availability") ?: JSONObject(),
                ),
                punctuality = parsePunctuality(
                    body.optJSONObject("punctuality") ?: JSONObject(),
                ),
                warnings = body.optJSONArray("warnings").strings(),
            )
        }
    }
}

data class OnlineAvailabilityDto(
    val status: String,
    val from: String,
    val to: String,
    val reason: String,
    val exchange: Boolean?,
    val items: List<OnlineSeatDto>,
    val message: String,
) {
    fun summary(): String {
        if (status != "ok") {
            return message.ifBlank { "暂不可用" }
        }
        val seats = items.map(OnlineSeatDto::describe)
            .filter(String::isNotBlank)
            .joinToString(" · ")
        val text = seats.ifBlank { message.ifBlank { "暂无可售席别" } }
        return if (exchange == true) "$text · 可积分兑换" else text
    }
}

data class OnlineSeatDto(
    val seat: String,
    val count: String,
    val price: Double?,
    val discount: Double?,
) {
    fun describe(): String = buildString {
        append(seat)
        append(' ')
        append(count)
        price?.let {
            append(" ¥")
            append(formatOnlineNumber(it))
        }
        discount?.let {
            append(' ')
            append(formatOnlineNumber(it))
            append("折")
        }
    }
}

data class OnlinePunctualityDto(
    val status: String,
    val delayMinutes: Long?,
    val expectedTime: String,
    val expectedKind: String,
    val estimated: Boolean?,
    val message: String,
) {
    fun summary(): String {
        if (status != "ok") {
            return message.ifBlank { "暂不可用" }
        }
        delayMinutes?.let { delay ->
            return if (delay > 0) "晚点 $delay 分钟" else "正点"
        }
        if (expectedTime.isNotBlank()) {
            val prefix = if (estimated == true) "预计 " else "时刻表 "
            val suffix = if (expectedKind == "arrive") " 到达" else " 出发"
            return "$prefix$expectedTime$suffix"
        }
        return message.ifBlank { "暂不可用" }
    }
}

object TrainRunStatus {
    const val Running = "running"
    const val Stopped = "stopped"
    const val Unknown = "unknown"
}

data class TrainRunStatusDto(
    val status: String,
) {
    val isRunning: Boolean get() = status == TrainRunStatus.Running
    val isStopped: Boolean get() = status == TrainRunStatus.Stopped

    companion object {
        fun parse(rawJson: String): TrainRunStatusDto {
            val body = JSONObject(rawJson)
            return TrainRunStatusDto(body.optString("status"))
        }
    }
}

private fun parseAvailability(json: JSONObject): OnlineAvailabilityDto = OnlineAvailabilityDto(
    status = json.optString("status"),
    from = json.optString("from"),
    to = json.optString("to"),
    reason = json.optString("reason"),
    exchange = json.optionalBoolean("exchange"),
    items = json.optJSONArray("items").objects().map(::parseSeat),
    message = json.optString("message"),
)

private fun parseSeat(json: JSONObject): OnlineSeatDto = OnlineSeatDto(
    seat = json.optString("seat"),
    count = json.optString("count"),
    price = json.optionalDouble("price"),
    discount = json.optionalDouble("discount"),
)

private fun parsePunctuality(json: JSONObject): OnlinePunctualityDto = OnlinePunctualityDto(
    status = json.optString("status"),
    delayMinutes = json.optionalLong("delayMinutes"),
    expectedTime = json.optString("expectedTime"),
    expectedKind = json.optString("expectedKind"),
    estimated = json.optionalBoolean("estimated"),
    message = json.optString("message"),
)

private fun JSONObject.optionalBoolean(name: String): Boolean? =
    if (has(name) && !isNull(name)) optBoolean(name) else null

private fun JSONObject.optionalLong(name: String): Long? =
    if (has(name) && !isNull(name)) optLong(name) else null

private fun JSONObject.optionalDouble(name: String): Double? {
    if (!has(name) || isNull(name)) return null
    val value = optDouble(name)
    return value.takeUnless(Double::isNaN)
}

private fun JSONArray?.objects(): List<JSONObject> {
    if (this == null) return emptyList()
    return (0 until length()).mapNotNull { optJSONObject(it) }
}

private fun JSONArray?.strings(): List<String> {
    if (this == null) return emptyList()
    return (0 until length())
        .map { optString(it) }
        .filter(String::isNotBlank)
}

internal fun formatOnlineNumber(value: Double): String {
    if (value % 1.0 == 0.0 && value in Long.MIN_VALUE.toDouble()..Long.MAX_VALUE.toDouble()) {
        return value.toLong().toString()
    }
    return value.toString()
}

internal fun OnlineSeatDto.isSeatAvailable(): Boolean {
    val text = count.trim()
    if (text.isEmpty() || text == "无" || text == "--") return false
    if (text.all { it in '0'..'9' }) {
        return text.trimStart('0').isNotEmpty()
    }
    return text == "有" || text == "充足"
}

internal fun JourneyLegDto.onlineKey(): String = onlineLegKey(
    trainCode = trainCode,
    serviceDate = onlineDate.ifBlank { serviceDate },
    fromStation = fromStation,
    toStation = toStation,
)

internal fun onlineLegKey(
    trainCode: String,
    serviceDate: String,
    fromStation: String,
    toStation: String,
): String = listOf(trainCode, serviceDate, fromStation, toStation).joinToString("\u0001")

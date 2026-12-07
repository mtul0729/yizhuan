package com.yizhuan.mobile.ui.search

import com.yizhuan.mobile.data.OnlineAvailabilityDto
import com.yizhuan.mobile.data.OnlinePunctualityDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.data.TrainRunStatus
import com.yizhuan.mobile.data.formatOnlineNumber
import com.yizhuan.mobile.data.isSeatAvailable
import java.text.ParsePosition
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

internal enum class AvailabilityTone {
    Available,
    Partial,
    SoldOut,
    Empty,
    Unavailable,
}

internal data class AvailabilityPresentation(
    val tone: AvailabilityTone,
    val label: String,
)

internal fun OnlineAvailabilityDto.presentation(
    runStatus: String = "",
): AvailabilityPresentation {
    if (status != "ok") {
        if (runStatus == TrainRunStatus.Stopped) {
            return AvailabilityPresentation(AvailabilityTone.Unavailable, "当日未开行")
        }
        if (runStatus == TrainRunStatus.Running && reason == "notFound") {
            return AvailabilityPresentation(AvailabilityTone.Empty, "可能未开售")
        }
        return AvailabilityPresentation(AvailabilityTone.Unavailable, "暂不可用")
    }
    if (items.isEmpty()) {
        return AvailabilityPresentation(AvailabilityTone.Empty, "无席别")
    }
    val available = items.count(OnlineSeatDto::isSeatAvailable)
    return when {
        available == 0 -> AvailabilityPresentation(AvailabilityTone.SoldOut, "已售罄")
        available < items.size -> AvailabilityPresentation(AvailabilityTone.Partial, "部分有票")
        else -> AvailabilityPresentation(AvailabilityTone.Available, "有票")
    }
}

internal fun OnlineSeatDto.countLabel(): String {
    val text = count.trim()
    return when {
        text.isEmpty() || text == "--" -> "待定"
        text == "有" -> "有票"
        text == "无" -> "无票"
        text.all { it in '0'..'9' } -> "$text 张"
        else -> text
    }
}

internal fun OnlineSeatDto.priceLabel(): String {
    val amount = price ?: return "票价未出"
    return buildString {
        append('¥')
        append(formatOnlineNumber(amount))
        val off = discount
        if (off != null && off > 0.0 && off < 10.0) {
            append(" · ")
            append(formatOnlineNumber(off))
            append("折")
        }
    }
}

internal fun OnlinePunctualityDto.compactSummary(): String {
    if (status != "ok") {
        return message.ifBlank { "暂无数据" }
    }
    delayMinutes?.let { delay ->
        return if (delay > 0) "晚点 $delay 分钟" else "正点"
    }
    if (expectedTime.isNotBlank()) {
        val prefix = if (estimated == true) "预计" else "时刻表"
        val suffix = if (expectedKind == "arrive") "到达" else "出发"
        return "$prefix $expectedTime $suffix"
    }
    return message.ifBlank { "暂无数据" }
}

internal fun formatOnlineFetchedAt(
    raw: String,
    timeZone: TimeZone = TimeZone.getDefault(),
): String {
    val text = raw.trim()
    if (text.isEmpty()) return ""
    val date = parseOnlineTimestamp(text) ?: return text
    return SimpleDateFormat("MM-dd HH:mm", Locale.getDefault())
        .apply { this.timeZone = timeZone }
        .format(date)
}

private val isoZuluPattern =
    Regex("""^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2})(?:\.\d+)?Z$""")
private val isoOffsetPattern =
    Regex("""^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2})(?:\.\d+)?([+-]\d{2}:?\d{2})$""")
private val utc = TimeZone.getTimeZone("UTC")

private fun parseOnlineTimestamp(text: String): Date? {
    isoZuluPattern.matchEntire(text)?.let { match ->
        val local = "${match.groupValues[1]}T${match.groupValues[2]}"
        return parseStrict(local, "yyyy-MM-dd'T'HH:mm:ss", utc)
    }
    isoOffsetPattern.matchEntire(text)?.let {
        return parseStrict(text, "yyyy-MM-dd'T'HH:mm:ssXXX", null)
    }
    return parseStrict(text, "yyyy-MM-dd HH:mm:ss", null)
        ?: parseStrict(text, "yyyy-MM-dd HH:mm", null)
}

private fun parseStrict(text: String, pattern: String, timeZone: TimeZone?): Date? {
    val format = SimpleDateFormat(pattern, Locale.US).apply {
        isLenient = false
        timeZone?.let { this.timeZone = it }
    }
    val position = ParsePosition(0)
    val date = format.parse(text, position) ?: return null
    return date.takeIf { position.index == text.length }
}

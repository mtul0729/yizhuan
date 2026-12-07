package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.data.onlineLegKey

enum class JourneySortField(val label: String) {
    Depart("出发时间"),
    Arrive("到达时间"),
    Duration("全程用时"),
    Price("票价总额"),
    Transfers("换乘次数"),
    Ride("车上时间"),
    Wait("等待时间"),
    HighSpeed("高铁段数"),
    ;

    companion object {
        fun fromName(name: String?): JourneySortField =
            entries.firstOrNull { it.name == name } ?: Duration
    }
}

enum class JourneySortDirection {
    Asc,
    Desc,
    ;

    companion object {
        fun fromName(name: String?): JourneySortDirection =
            entries.firstOrNull { it.name == name } ?: Asc
    }
}

data class JourneySort(
    val field: JourneySortField = JourneySortField.Duration,
    val direction: JourneySortDirection = JourneySortDirection.Asc,
)

fun journeySortDirectionText(
    field: JourneySortField,
    direction: JourneySortDirection,
): String {
    val forward = direction == JourneySortDirection.Asc
    return when (field) {
        JourneySortField.Depart,
        JourneySortField.Arrive,
        -> if (forward) "早→晚" else "晚→早"

        JourneySortField.Duration,
        JourneySortField.Ride,
        JourneySortField.Wait,
        -> if (forward) "短→长" else "长→短"

        JourneySortField.Price -> if (forward) "低→高" else "高→低"
        JourneySortField.Transfers,
        JourneySortField.HighSpeed,
        -> if (forward) "少→多" else "多→少"
    }
}

fun sortJourneyViews(
    views: List<JourneyViewDto>,
    onlineByLeg: Map<String, LegOnlineUi>,
    sort: JourneySort,
): List<JourneyViewDto> {
    val direction = if (sort.direction == JourneySortDirection.Asc) 1 else -1
    return views.mapIndexed { index, view ->
        val value = journeySortValue(view, onlineByLeg, sort.field)
        Triple(view, index, value)
    }.sortedWith { left, right ->
        val byValue = compareSortValues(left.third, right.third, direction)
        if (byValue != 0) return@sortedWith byValue
        val byDuration = left.first.durationMinutes - right.first.durationMinutes
        if (byDuration != 0) return@sortedWith byDuration
        val byTransfers = left.first.transferCount - right.first.transferCount
        if (byTransfers != 0) return@sortedWith byTransfers
        val byDepart = left.first.firstDep - right.first.firstDep
        if (byDepart != 0) return@sortedWith byDepart
        left.second - right.second
    }.map { it.first }
}

private fun journeySortValue(
    view: JourneyViewDto,
    onlineByLeg: Map<String, LegOnlineUi>,
    field: JourneySortField,
): Double? = when (field) {
    JourneySortField.Depart -> view.firstDep.toDouble()
    JourneySortField.Arrive -> view.arrival.toDouble()
    JourneySortField.Duration -> view.durationMinutes.toDouble()
    JourneySortField.Price -> planTotalPrice(view, onlineByLeg)
    JourneySortField.Transfers -> view.transferCount.toDouble()
    JourneySortField.Ride -> view.header.rideMinutes.toDouble()
    JourneySortField.Wait -> view.lines.sumOf { line ->
        if (line is JourneyLineDto.Wait) line.minutes else 0
    }.toDouble()
    JourneySortField.HighSpeed -> view.highSpeedLegs.toDouble()
}

private fun compareSortValues(
    left: Double?,
    right: Double?,
    direction: Int,
): Int {
    if (left == null && right == null) return 0
    if (left == null) return 1
    if (right == null) return -1
    return when {
        left < right -> -direction
        left > right -> direction
        else -> 0
    }
}

/**
 * 只有每一段都拿到已知最低票价时才返回总额；缺任何一段都视为未知。
 */
fun planTotalPrice(
    view: JourneyViewDto,
    onlineByLeg: Map<String, LegOnlineUi>,
): Double? {
    val legs = view.lines.filterIsInstance<JourneyLineDto.Leg>().map { it.leg }
    if (legs.isEmpty()) return 0.0
    var total = 0.0
    for (leg in legs) {
        val key = onlineLegKey(
            trainCode = leg.trainCode,
            serviceDate = leg.onlineDate.ifBlank { leg.serviceDate },
            fromStation = leg.fromStation,
            toStation = leg.toStation,
        )
        val price = lowestPrice(onlineByLeg[key]) ?: return null
        total += price
    }
    return total
}

private fun lowestPrice(ui: LegOnlineUi?): Double? {
    val result = ui?.result ?: return null
    val availability = result.availability
    if (availability.status != "ok") return null
    return availability.items
        .filter(::hasAvailableSeat)
        .mapNotNull(OnlineSeatDto::price)
        .minOrNull()
}

private fun hasAvailableSeat(item: OnlineSeatDto): Boolean {
    val count = item.count.trim()
    if (count.isEmpty() || count == "无" || count == "--") return false
    count.toIntOrNull()?.let { return it > 0 }
    return count == "有" || count == "充足"
}

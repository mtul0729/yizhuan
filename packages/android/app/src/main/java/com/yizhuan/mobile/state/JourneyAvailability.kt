package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.isSeatAvailable
import com.yizhuan.mobile.data.onlineKey

enum class JourneyAvailability {
    Available,
    Partial,
    SoldOut,
    Unverified,
    Failed,
}

data class JourneyOnlineSummary(
    val availability: JourneyAvailability,
    val verified: Boolean,
    val availableLegs: Int,
    val totalLegs: Int,
)

data class JourneyAvailabilityStats(
    val totalJourneys: Int,
    val availableJourneys: Int,
    val pendingJourneys: Int,
    val partialJourneys: Int,
    val soldOutJourneys: Int,
    val failedJourneys: Int,
    val pendingLegs: Int,
    val totalLegs: Int,
) {
    val verifiedJourneys: Int get() = totalJourneys - pendingJourneys
}

fun journeyLegs(view: JourneyViewDto): List<JourneyLegDto> =
    view.lines.filterIsInstance<JourneyLineDto.Leg>().map { it.leg }

fun needsOnlineVerification(ui: LegOnlineUi?): Boolean =
    ui == null ||
        ui.status == OnlineStatus.Idle ||
        ui.status == OnlineStatus.Failed ||
        (ui.status == OnlineStatus.Loaded && ui.result?.availability?.status != "ok")

/**
 * 方案只有在每一段都拿到 `ok` 结果后才能判定余票。
 *
 * 任一段未查询或加载中都是“未核验”；任一段失败或结果不可用都是“查询失败”。
 * 已核验的方案里，只有每一段至少一个席别有票才算“有票”。
 */
fun journeyOnlineSummary(
    view: JourneyViewDto,
    onlineByLeg: Map<String, LegOnlineUi>,
): JourneyOnlineSummary {
    val legs = journeyLegs(view)
    if (legs.isEmpty()) {
        return JourneyOnlineSummary(
            availability = JourneyAvailability.Unverified,
            verified = false,
            availableLegs = 0,
            totalLegs = 0,
        )
    }
    var unverified = false
    var failed = false
    var availableLegs = 0
    var verifiedLegs = 0
    for (leg in legs) {
        val ui = onlineByLeg[leg.onlineKey()]
        when {
            ui == null || ui.status == OnlineStatus.Idle || ui.status == OnlineStatus.Loading -> {
                unverified = true
            }

            ui.status == OnlineStatus.Failed -> failed = true
            else -> {
                val result = ui.result
                if (result == null || result.availability.status != "ok") {
                    failed = true
                } else {
                    verifiedLegs += 1
                    if (result.availability.items.any { it.isSeatAvailable() }) {
                        availableLegs += 1
                    }
                }
            }
        }
    }
    val verified = !unverified && !failed && verifiedLegs == legs.size
    val availability = when {
        unverified -> JourneyAvailability.Unverified
        failed -> JourneyAvailability.Failed
        availableLegs == legs.size -> JourneyAvailability.Available
        availableLegs > 0 -> JourneyAvailability.Partial
        else -> JourneyAvailability.SoldOut
    }
    return JourneyOnlineSummary(
        availability = availability,
        verified = verified,
        availableLegs = availableLegs,
        totalLegs = legs.size,
    )
}

fun filterJourneysByAvailability(
    views: List<JourneyViewDto>,
    onlineByLeg: Map<String, LegOnlineUi>,
): List<JourneyViewDto> = views.filter { view ->
    journeyOnlineSummary(view, onlineByLeg).availability == JourneyAvailability.Available
}

fun journeyAvailabilityStats(
    views: List<JourneyViewDto>,
    onlineByLeg: Map<String, LegOnlineUi>,
): JourneyAvailabilityStats {
    var available = 0
    var pending = 0
    var partial = 0
    var soldOut = 0
    var failed = 0
    views.forEach { view ->
        when (journeyOnlineSummary(view, onlineByLeg).availability) {
            JourneyAvailability.Available -> available += 1
            JourneyAvailability.Unverified -> pending += 1
            JourneyAvailability.Partial -> partial += 1
            JourneyAvailability.SoldOut -> soldOut += 1
            JourneyAvailability.Failed -> failed += 1
        }
    }
    val legs = views
        .flatMap(::journeyLegs)
        .distinctBy(JourneyLegDto::onlineKey)
    return JourneyAvailabilityStats(
        totalJourneys = views.size,
        availableJourneys = available,
        pendingJourneys = pending,
        partialJourneys = partial,
        soldOutJourneys = soldOut,
        failedJourneys = failed,
        pendingLegs = legs.count {
            needsOnlineVerification(onlineByLeg[it.onlineKey()])
        },
        totalLegs = legs.size,
    )
}

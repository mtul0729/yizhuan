package com.yizhuan.mobile.data

data class ActualRoute(
    val fromStation: String,
    val toStation: String,
)

/**
 * 推导实际上车站和实际下车站。
 *
 * 首站优先取第一条乘车段，其次才取第一条同城接驳；末站优先取最后一条
 * 到达行，其次最后一条乘车段，最后才回退到同城接驳。
 */
fun actualRoute(view: JourneyViewDto): ActualRoute {
    val firstLeg = view.lines.asSequence()
        .filterIsInstance<JourneyLineDto.Leg>()
        .firstOrNull()
        ?.leg
    val firstCity = view.lines.asSequence()
        .filterIsInstance<JourneyLineDto.City>()
        .firstOrNull()
        ?.city
    val lastArrive = view.lines.asSequence()
        .filterIsInstance<JourneyLineDto.Arrive>()
        .lastOrNull()
    val lastLeg = view.lines.asSequence()
        .filterIsInstance<JourneyLineDto.Leg>()
        .lastOrNull()
        ?.leg
    val lastCity = view.lines.asSequence()
        .filterIsInstance<JourneyLineDto.City>()
        .lastOrNull()
        ?.city

    return ActualRoute(
        fromStation = firstLeg?.fromStation?.takeIf(String::isNotBlank)
            ?: firstCity?.fromStation?.takeIf(String::isNotBlank)
            ?: "",
        toStation = lastArrive?.station?.takeIf(String::isNotBlank)
            ?: lastLeg?.toStation?.takeIf(String::isNotBlank)
            ?: lastCity?.toStation?.takeIf(String::isNotBlank)
            ?: "",
    )
}

package com.yizhuan.mobile.data

data class StationOption(
    val name: String,
    val count: Int,
)

data class ResultStationFilters(
    val origins: List<StationOption>,
    val destinations: List<StationOption>,
)

fun stationFilters(views: List<JourneyViewDto>): ResultStationFilters {
    val origins = linkedMapOf<String, Int>()
    val destinations = linkedMapOf<String, Int>()
    views.forEach { view ->
        val route = actualRoute(view)
        route.fromStation.takeIf(String::isNotBlank)?.let { station ->
            origins[station] = (origins[station] ?: 0) + 1
        }
        route.toStation.takeIf(String::isNotBlank)?.let { station ->
            destinations[station] = (destinations[station] ?: 0) + 1
        }
    }
    return ResultStationFilters(
        origins = origins.map { StationOption(it.key, it.value) },
        destinations = destinations.map { StationOption(it.key, it.value) },
    )
}

fun filterJourneys(
    views: List<JourneyViewDto>,
    origin: String?,
    destination: String?,
): List<JourneyViewDto> = views.filter { view ->
    val route = actualRoute(view)
    (origin.isNullOrBlank() || route.fromStation == origin) &&
        (destination.isNullOrBlank() || route.toStation == destination)
}

fun journeyCopyText(view: JourneyViewDto): String = buildString {
    val route = actualRoute(view)
    append(route.fromStation)
    append(" → ")
    appendLine(route.toStation)
    if (view.travelDate.isNotBlank()) {
        appendLine("乘车日期：${view.travelDate}")
    }
    appendLine(view.header.text)
    val legs = view.lines.filterIsInstance<JourneyLineDto.Leg>().map { it.leg }
    val crossDay = legs.any { leg ->
        leg.onlineDate.isNotBlank() && leg.onlineDate != view.travelDate
    }
    view.lines.forEach { line ->
        lineText(line, showLegDate = crossDay)?.let(::appendLine)
    }
    view.tight?.let { tight ->
        append("紧接续：换乘间隔 ")
        append(tight.gapMinutes)
        append(" 分钟，最短换乘 ")
        append(tight.minTransferMinutes)
        appendLine(" 分钟")
    }
}

private fun lineText(line: JourneyLineDto, showLegDate: Boolean): String? = when (line) {
    is JourneyLineDto.Leg -> {
        val leg = line.leg
        buildString {
            append("${leg.trainCode} ${leg.fromStation} ${leg.departText} → ")
            append("${leg.toStation} ${leg.arriveText}（${leg.durationText}）")
            if (showLegDate && leg.onlineDate.isNotBlank()) {
                append(" 〔乘车日 ${leg.onlineDate}〕")
            }
        }
    }

    is JourneyLineDto.Wait -> "等待 ${line.minutes} 分钟"
    is JourneyLineDto.City -> {
        "同城接驳 ${line.city.fromStation} → ${line.city.toStation}" +
            "（${line.city.minutes} 分钟）"
    }

    is JourneyLineDto.Arrive -> "到达 ${line.station} ${line.arriveText}"
    is JourneyLineDto.Unknown -> line.kind.takeIf(String::isNotBlank)
        ?.let { "未识别行程段：$it" }
}

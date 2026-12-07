package com.yizhuan.mobile.data

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

data class SearchOutcomeDto(
    val journeyCount: Int,
    val views: List<JourneyViewDto>,
    val stats: String,
    val text: String,
    val networkNotice: String,
    val modeTitle: String,
    val truncated: Boolean,
    val hubs: List<HubRecommendationDto>,
    val dataAsOf: String,
    val travelDate: String,
    val staleNotice: String,
) {
    companion object {
        fun parse(rawJson: String): SearchParseResult = try {
            val body = JSONObject(rawJson)
            val travelDate = body.optString("travelDate")
            val views = body.optJSONArray("views").objects()
                .map { parseJourneyView(it, travelDate) }
            val hubs = body.optJSONArray("hubs").objects().map(::parseHub)
            SearchParseResult.Success(
                outcome = SearchOutcomeDto(
                    journeyCount = maxOf(
                        body.optJSONArray("journeys")?.length() ?: 0,
                        views.size,
                    ),
                    views = views,
                    stats = body.optString("stats"),
                    text = body.optString("text"),
                    networkNotice = body.optString("networkNotice"),
                    modeTitle = body.optString("modeTitle"),
                    truncated = body.optBoolean("truncated"),
                    hubs = hubs,
                    dataAsOf = body.optString("dataAsOf"),
                    travelDate = travelDate,
                    staleNotice = body.optString("staleNotice"),
                ),
                rawJson = rawJson,
            )
        } catch (error: JSONException) {
            SearchParseResult.Failure(
                rawJson = rawJson,
                message = error.message ?: "搜索结果 JSON 解析失败",
            )
        }
    }
}

sealed interface SearchParseResult {
    val rawJson: String

    data class Success(
        val outcome: SearchOutcomeDto,
        override val rawJson: String,
    ) : SearchParseResult

    data class Failure(
        override val rawJson: String,
        val message: String,
    ) : SearchParseResult
}

data class JourneyViewDto(
    val index: Int,
    val signature: String,
    val header: JourneyViewHeaderDto,
    val lines: List<JourneyLineDto>,
    val firstDep: Int,
    val arrival: Int,
    val departText: String,
    val arriveText: String,
    val durationMinutes: Int,
    val transferCount: Int,
    val highSpeedLegs: Int,
    val tight: TightTransferDto?,
    /** 本次查询的乘车日；每段实际乘车日见 `JourneyLegDto.onlineDate`。 */
    val travelDate: String,
)

data class JourneyViewHeaderDto(
    val text: String,
    val durationMinutes: Int,
    val durationText: String,
    val spanDays: Int,
    val transferCount: Int,
    val highSpeedLegs: Int,
    val cityLegCount: Int,
    val rideMinutes: Int,
    val rideText: String,
)

sealed interface JourneyLineDto {
    data class Leg(val leg: JourneyLegDto) : JourneyLineDto

    data class Wait(val minutes: Int) : JourneyLineDto

    data class City(val city: JourneyCityDto) : JourneyLineDto

    data class Arrive(
        val station: String,
        val arriveMinutes: Int,
        val arriveText: String,
    ) : JourneyLineDto

    data class Unknown(
        val kind: String,
        val raw: JSONObject,
    ) : JourneyLineDto
}

data class JourneyLegDto(
    val trainCode: String,
    val serviceDate: String,
    val fromStation: String,
    val toStation: String,
    val departMinutes: Int,
    val arriveMinutes: Int,
    val departText: String,
    val arriveText: String,
    val durationMinutes: Int,
    val durationText: String,
    val fromPlatform: String,
    val toPlatform: String,
    /**
     * 12306 查询日期：搜索乘车日 + 该段跨日偏移。
     *
     * `serviceDate` 是时刻表数据的基线日期，不代表用户查询的日期。
     */
    val onlineDate: String = serviceDate,
)

data class JourneyCityDto(
    val fromStation: String,
    val toStation: String,
    val startMinutes: Int,
    val endMinutes: Int,
    val startText: String,
    val endText: String,
    val minutes: Int,
    val source: String,
)

data class TightTransferDto(
    val gapMinutes: Int,
    val minTransferMinutes: Int,
    val savedMinutes: Int,
)

data class HubRecommendationDto(
    val stationId: Int,
    val station: String,
    val prevMinutes: Int,
    val prevTrains: Int,
    val nextMinutes: Int,
    val nextTrains: Int,
    val totalMinutes: Int,
)

private fun parseJourneyView(json: JSONObject, travelDate: String): JourneyViewDto = JourneyViewDto(
    index = json.optInt("index"),
    signature = json.optString("signature"),
    header = parseHeader(json.optJSONObject("header") ?: JSONObject()),
    lines = json.optJSONArray("lines").objects().map { parseLine(it, travelDate) },
    firstDep = json.optInt("firstDep"),
    arrival = json.optInt("arrival"),
    departText = json.optString("departText"),
    arriveText = json.optString("arriveText"),
    durationMinutes = json.optInt("durationMinutes"),
    transferCount = json.optInt("transferCount"),
    highSpeedLegs = json.optInt("highSpeedLegs"),
    tight = json.optJSONObject("tight")?.let(::parseTight),
    travelDate = travelDate,
)

private fun parseHeader(json: JSONObject): JourneyViewHeaderDto = JourneyViewHeaderDto(
    text = json.optString("text"),
    durationMinutes = json.optInt("durationMinutes"),
    durationText = json.optString("durationText"),
    spanDays = json.optInt("spanDays"),
    transferCount = json.optInt("transferCount"),
    highSpeedLegs = json.optInt("highSpeedLegs"),
    cityLegCount = json.optInt("cityLegCount"),
    rideMinutes = json.optInt("rideMinutes"),
    rideText = json.optString("rideText"),
)

private fun parseLine(json: JSONObject, travelDate: String): JourneyLineDto =
    when (json.optString("kind")) {
        "leg" -> JourneyLineDto.Leg(parseLeg(json, travelDate))
        "wait" -> JourneyLineDto.Wait(json.optInt("minutes"))
        "city" -> JourneyLineDto.City(parseCity(json))
        "arrive" -> JourneyLineDto.Arrive(
            station = json.optString("station"),
            arriveMinutes = json.optInt("arriveMinutes"),
            arriveText = json.optString("arriveText"),
        )
        else -> JourneyLineDto.Unknown(
            kind = json.optString("kind"),
            raw = json,
        )
    }

private fun parseLeg(json: JSONObject, travelDate: String): JourneyLegDto {
    val serviceDate = json.optString("serviceDate")
    val departMinutes = json.optInt("departMinutes")
    return JourneyLegDto(
        trainCode = json.optString("trainCode"),
        serviceDate = serviceDate,
        fromStation = json.optString("fromStation"),
        toStation = json.optString("toStation"),
        departMinutes = departMinutes,
        arriveMinutes = json.optInt("arriveMinutes"),
        departText = json.optString("departText"),
        arriveText = json.optString("arriveText"),
        durationMinutes = json.optInt("durationMinutes"),
        durationText = json.optString("durationText"),
        fromPlatform = json.optString("fromPlatform"),
        toPlatform = json.optString("toPlatform"),
        onlineDate = shiftIsoDate(
            travelDate = travelDate,
            days = Math.floorDiv(departMinutes, MINUTES_PER_DAY),
        ).ifBlank { serviceDate },
    )
}

private const val MINUTES_PER_DAY = 1_440

internal fun shiftIsoDate(travelDate: String, days: Int): String {
    if (travelDate.isBlank()) return ""
    val format = SimpleDateFormat("yyyy-MM-dd", Locale.US).apply { isLenient = false }
    val parsed = format.parse(travelDate) ?: return ""
    val shifted = Calendar.getInstance().apply {
        time = parsed
        add(Calendar.DAY_OF_MONTH, days)
    }
    return format.format(shifted.time)
}

private fun parseCity(json: JSONObject): JourneyCityDto = JourneyCityDto(
    fromStation = json.optString("fromStation"),
    toStation = json.optString("toStation"),
    startMinutes = json.optInt("startMinutes"),
    endMinutes = json.optInt("endMinutes"),
    startText = json.optString("startText"),
    endText = json.optString("endText"),
    minutes = json.optInt("minutes"),
    source = json.optString("source"),
)

private fun parseTight(json: JSONObject): TightTransferDto = TightTransferDto(
    gapMinutes = json.optInt("gapMinutes"),
    minTransferMinutes = json.optInt("minTransferMinutes"),
    savedMinutes = json.optInt("savedMinutes"),
)

private fun parseHub(json: JSONObject): HubRecommendationDto = HubRecommendationDto(
    stationId = json.optInt("stationId"),
    station = json.optString("station"),
    prevMinutes = json.optInt("prevMinutes"),
    prevTrains = json.optInt("prevTrains"),
    nextMinutes = json.optInt("nextMinutes"),
    nextTrains = json.optInt("nextTrains"),
    totalMinutes = json.optInt("totalMinutes"),
)

private fun JSONArray?.objects(): List<JSONObject> {
    if (this == null) return emptyList()
    return buildList {
        for (index in 0 until length()) {
            optJSONObject(index)?.let(::add)
        }
    }
}

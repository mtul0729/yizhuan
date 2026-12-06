package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.SearchParseResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ResultCandidateFiltersTest {
    private val beijing = StationCandidate(
        name = "北京",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 2,
        stations = listOf("北京南", "北京西"),
    )
    private val tianjin = StationCandidate(name = "天津南")
    private val nanjing = StationCandidate(name = "南京南")
    private val shanghai = StationCandidate(
        name = "上海",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 2,
        stations = listOf("上海虹桥", "上海南"),
    )
    private val hangzhou = StationCandidate(name = "杭州东")
    private val ningbo = StationCandidate(name = "宁波")

    @Test
    fun `candidate options aggregate cities and keep zero counts`() {
        val views = views()

        val origins = candidateFilterOptions(views, listOf(beijing, tianjin, nanjing))
        val destinations = destinationCandidateFilterOptions(
            views,
            listOf(shanghai, hangzhou, ningbo),
        )

        assertEquals(listOf("北京", "天津南", "南京南"), origins.map { it.candidate.name })
        assertEquals(listOf(3, 1, 0), origins.map { it.count })
        assertEquals(listOf("上海", "杭州东", "宁波"), destinations.map { it.candidate.name })
        assertEquals(listOf(3, 1, 0), destinations.map { it.count })
    }

    @Test
    fun `candidate filter preserves core order and combines with actual station`() {
        val views = views()

        val beijingOnly = filterResultJourneys(
            views = views,
            originCandidate = beijing,
            destinationCandidate = null,
            originStation = null,
            destinationStation = null,
        )
        assertEquals(listOf("G1", "G2", "G4"), trainCodes(beijingOnly))

        val beijingToShanghai = filterResultJourneys(
            views = views,
            originCandidate = beijing,
            destinationCandidate = shanghai,
            originStation = null,
            destinationStation = null,
        )
        assertEquals(listOf("G1", "G4"), trainCodes(beijingToShanghai))

        val combined = filterResultJourneys(
            views = views,
            originCandidate = beijing,
            destinationCandidate = shanghai,
            originStation = "北京南",
            destinationStation = "上海虹桥",
        )
        assertEquals(listOf("G1"), trainCodes(combined))
    }

    @Test
    fun `candidate and station filters can produce an empty combination`() {
        val empty = filterResultJourneys(
            views = views(),
            originCandidate = tianjin,
            destinationCandidate = null,
            originStation = null,
            destinationStation = "上海虹桥",
        )

        assertTrue(empty.isEmpty())
    }

    @Test
    fun `summary includes city station counts and compacts long candidate lists`() {
        val summary = queryCandidateSummary(
            originCandidates = listOf(beijing, tianjin),
            destinationCandidates = listOf(shanghai, hangzhou, ningbo),
        )

        assertEquals(
            "查询：北京（2 站）、天津南 → 上海（2 站）、杭州东 等 3 个",
            summary,
        )
        assertEquals(
            "已搜索 2 个出发候选、3 个到达候选。",
            searchedCandidateSummary(listOf(beijing, tianjin), listOf(shanghai, hangzhou, ningbo)),
        )
    }

    private fun views(): List<JourneyViewDto> {
        val result = SearchOutcomeDto.parse(
            outcome(
                view("G1", "北京南", "上海虹桥"),
                view("G2", "北京西", "杭州东"),
                view("G3", "天津南", "上海南"),
                view("G4", "北京南", "上海南"),
            ),
        )
        check(result is SearchParseResult.Success)
        return result.outcome.views
    }

    private fun trainCodes(views: List<JourneyViewDto>): List<String> =
        views.map { (it.lines.first() as JourneyLineDto.Leg).leg.trainCode }

    private fun outcome(vararg views: String): String = """
        {
          "journeys": [],
          "views": [${views.joinToString(",")}],
          "stats": "4 个方案",
          "text": "示例结果",
          "networkNotice": "",
          "modeTitle": "高铁优先",
          "truncated": false,
          "hubs": [],
          "dataAsOf": "2026-12-06",
          "travelDate": "2026-12-06",
          "staleNotice": ""
        }
    """.trimIndent()

    private fun view(trainCode: String, from: String, to: String): String = """
        {
          "index": 0,
          "signature": "$trainCode@2026-12-06",
          "header": {
            "text": "2小时 · 换乘0次 · 高铁1段",
            "durationMinutes": 120,
            "durationText": "2小时",
            "spanDays": 0,
            "transferCount": 0,
            "highSpeedLegs": 1,
            "cityLegCount": 0,
            "rideMinutes": 120,
            "rideText": "2小时"
          },
          "lines": [{
            "kind": "leg",
            "trainCode": "$trainCode",
            "serviceDate": "2026-12-06",
            "fromStation": "$from",
            "toStation": "$to",
            "departMinutes": 480,
            "arriveMinutes": 600,
            "departText": "08:00",
            "arriveText": "10:00",
            "durationMinutes": 120,
            "durationText": "2小时",
            "fromPlatform": "",
            "toPlatform": ""
          }, {
            "kind": "arrive",
            "station": "$to",
            "arriveMinutes": 600,
            "arriveText": "10:00"
          }],
          "firstDep": 480,
          "arrival": 600,
          "departText": "08:00",
          "arriveText": "10:00",
          "durationMinutes": 120,
          "transferCount": 0,
          "highSpeedLegs": 1,
          "tight": null
        }
    """.trimIndent()
}

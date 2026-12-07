package com.yizhuan.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchDtoTest {
    @Test
    fun `parses multi leg journey and actual route`() {
        val result = SearchOutcomeDto.parse(
            outcome(
                view(
                    lines = listOf(
                        city("北京西", "北京南"),
                        leg("G1", "北京南", "上海虹桥"),
                        wait(20),
                        leg("G2", "上海虹桥", "杭州东"),
                        arrive("杭州东"),
                    ),
                    tight = """{"gapMinutes":20,"minTransferMinutes":15,"savedMinutes":5}""",
                ),
            ),
        )

        assertTrue(result is SearchParseResult.Success)
        val parsed = (result as SearchParseResult.Success).outcome
        assertEquals(1, parsed.journeyCount)
        assertEquals(1, parsed.views.size)
        assertEquals("高铁优先", parsed.modeTitle)
        assertEquals("2026-12-06", parsed.dataAsOf)
        assertEquals(1, parsed.hubs.size)
        assertEquals("武汉", parsed.hubs.first().station)

        val journey = parsed.views.first()
        assertEquals("6小时1分", journey.header.durationText)
        assertEquals(1, journey.header.transferCount)
        assertEquals(5, journey.lines.size)
        assertTrue(journey.lines[0] is JourneyLineDto.City)
        assertTrue(journey.lines[1] is JourneyLineDto.Leg)
        assertTrue(journey.lines[2] is JourneyLineDto.Wait)
        assertTrue(journey.lines[3] is JourneyLineDto.Leg)
        assertTrue(journey.lines[4] is JourneyLineDto.Arrive)
        assertEquals(20, journey.tight?.gapMinutes)
        assertEquals(ActualRoute("北京南", "杭州东"), actualRoute(journey))
    }

    @Test
    fun `falls back to final leg when arrive line is missing`() {
        val journey = parseSingle(
            view(lines = listOf(leg("D1", "天津", "济南"))),
        )

        assertEquals(ActualRoute("天津", "济南"), actualRoute(journey))
    }

    @Test
    fun `filters by actual stations without reordering`() {
        val views = parseViews(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "北京南", "杭州东"), arrive("杭州东"))),
            view(lines = listOf(leg("G3", "天津南", "杭州东"), arrive("杭州东"))),
        )

        val filters = stationFilters(views)
        assertEquals(
            listOf(StationOption("北京南", 2), StationOption("天津南", 1)),
            filters.origins,
        )
        assertEquals(
            listOf(StationOption("上海虹桥", 1), StationOption("杭州东", 2)),
            filters.destinations,
        )
        assertEquals(
            listOf("G2"),
            filterJourneys(views, "北京南", "杭州东")
                .map { (it.lines[0] as JourneyLineDto.Leg).leg.trainCode },
        )
        assertEquals(
            listOf("G2", "G3"),
            filterJourneys(views, null, "杭州东")
                .map { (it.lines[0] as JourneyLineDto.Leg).leg.trainCode },
        )
    }

    @Test
    fun `copy text uses actual stations and line details`() {
        val journey = parseSingle(
            view(
                lines = listOf(
                    leg("G1", "北京南", "上海虹桥"),
                    wait(20),
                    arrive("上海虹桥"),
                ),
                tight = """{"gapMinutes":10,"minTransferMinutes":15,"savedMinutes":5}""",
            ),
        )

        val text = journeyCopyText(journey)
        assertTrue(text.startsWith("北京南 → 上海虹桥\n"))
        assertTrue(text.contains("乘车日期：2026-12-06"))
        assertTrue(text.contains("G1 北京南 08:00 → 上海虹桥 10:00（2小时）"))
        assertTrue(text.contains("等待 20 分钟"))
        assertTrue(text.contains("紧接续：换乘间隔 10 分钟，最短换乘 15 分钟"))
    }

    @Test
    fun `copy text shows each leg date when the plan crosses midnight`() {
        val journey = parseSingle(
            view(
                lines = listOf(
                    leg("G1", "北京南", "上海虹桥", departMinutes = 1_380),
                    wait(20),
                    leg("G2", "上海虹桥", "杭州东", departMinutes = 1_500),
                    arrive("杭州东"),
                ),
            ),
            travelDate = "2026-12-10",
        )

        val text = journeyCopyText(journey)
        assertTrue(text.contains("乘车日期：2026-12-10"))
        assertTrue(text.contains("G1 北京南 08:00 → 上海虹桥 10:00（2小时） 〔乘车日 2026-12-10〕"))
        assertTrue(text.contains("G2 上海虹桥 08:00 → 杭州东 10:00（2小时） 〔乘车日 2026-12-11〕"))
    }

    @Test
    fun `falls back to city links when there is no leg`() {
        val journey = parseSingle(
            view(
                lines = listOf(
                    city("北京", "北京南"),
                    city("北京南", "北京西"),
                ),
            ),
        )

        assertEquals(ActualRoute("北京", "北京西"), actualRoute(journey))
    }

    @Test
    fun `keeps unknown line kinds without failing the result`() {
        val journey = parseSingle(
            view(
                lines = listOf(
                    unknown("ferry"),
                    leg("G9", "南京南", "上海虹桥"),
                    arrive("上海虹桥"),
                ),
            ),
        )

        val unknown = journey.lines.first() as JourneyLineDto.Unknown
        assertEquals("ferry", unknown.kind)
        assertEquals(ActualRoute("南京南", "上海虹桥"), actualRoute(journey))
    }

    @Test
    fun `keeps raw json when parsing fails`() {
        val raw = """{"views": ["""
        val result = SearchOutcomeDto.parse(raw)

        assertTrue(result is SearchParseResult.Failure)
        val failure = result as SearchParseResult.Failure
        assertEquals(raw, failure.rawJson)
        assertTrue(failure.message.isNotBlank())
    }

    @Test
    fun `online date follows travel date instead of timetable service date`() {
        val journey = parseSingle(
            view(
                lines = listOf(
                    leg("G1", "北京南", "上海虹桥", departMinutes = 1_500),
                    arrive("上海虹桥"),
                ),
            ),
            travelDate = "2026-12-12",
        )

        val leg = (journey.lines[0] as JourneyLineDto.Leg).leg
        assertEquals("2026-12-06", leg.serviceDate)
        assertEquals("2026-12-13", leg.onlineDate)
    }

    private fun parseSingle(
        viewJson: String,
        travelDate: String = "2026-12-06",
    ): JourneyViewDto {
        val result = SearchOutcomeDto.parse(outcome(viewJson, travelDate = travelDate))
        assertTrue(result is SearchParseResult.Success)
        return (result as SearchParseResult.Success).outcome.views.single()
    }

    private fun parseViews(vararg views: String): List<JourneyViewDto> {
        val result = SearchOutcomeDto.parse(outcome(*views))
        assertTrue(result is SearchParseResult.Success)
        return (result as SearchParseResult.Success).outcome.views
    }

    private fun outcome(vararg views: String, travelDate: String = "2026-12-06"): String = """
        {
          "journeys": [],
          "views": [${views.joinToString(",")}],
          "stats": "1 个方案",
          "text": "示例结果",
          "networkNotice": "",
          "modeTitle": "高铁优先",
          "truncated": false,
          "hubs": [
            {
              "stationId": 7,
              "station": "武汉",
              "prevMinutes": 120,
              "prevTrains": 3,
              "nextMinutes": 150,
              "nextTrains": 4,
              "totalMinutes": 270
            }
          ],
          "dataAsOf": "2026-12-06",
          "travelDate": "$travelDate",
          "staleNotice": ""
        }
    """.trimIndent()

    private fun view(
        lines: List<String>,
        tight: String = "null",
    ): String = """
        {
          "index": 0,
          "signature": "T1@2026-12-06:1>2;",
          "header": {
            "text": "6小时1分 · 换乘1次 · 高铁2段",
            "durationMinutes": 361,
            "durationText": "6小时1分",
            "spanDays": 0,
            "transferCount": 1,
            "highSpeedLegs": 2,
            "cityLegCount": 1,
            "rideMinutes": 341,
            "rideText": "5小时41分"
          },
          "lines": [${lines.joinToString(",")}],
          "firstDep": 480,
          "arrival": 841,
          "departText": "08:00",
          "arriveText": "14:01",
          "durationMinutes": 361,
          "transferCount": 1,
          "highSpeedLegs": 2,
          "tight": $tight
        }
    """.trimIndent()

    private fun leg(
        trainCode: String,
        from: String,
        to: String,
        departMinutes: Int = 480,
    ): String = """
        {
          "kind": "leg",
          "trainCode": "$trainCode",
          "serviceDate": "2026-12-06",
          "fromStation": "$from",
          "toStation": "$to",
          "departMinutes": $departMinutes,
          "arriveMinutes": 600,
          "departText": "08:00",
          "arriveText": "10:00",
          "durationMinutes": 120,
          "durationText": "2小时",
          "fromPlatform": "1",
          "toPlatform": "2"
        }
    """.trimIndent()

    private fun city(from: String, to: String): String = """
        {
          "kind": "city",
          "fromStation": "$from",
          "toStation": "$to",
          "startMinutes": 450,
          "endMinutes": 470,
          "startText": "07:30",
          "endText": "07:50",
          "minutes": 20,
          "source": "local"
        }
    """.trimIndent()

    private fun wait(minutes: Int): String = """{"kind":"wait","minutes":$minutes}"""

    private fun arrive(station: String): String =
        """{"kind":"arrive","station":"$station","arriveMinutes":841,"arriveText":"14:01"}"""

    private fun unknown(kind: String): String = """{"kind":"$kind","station":"未知"}"""
}

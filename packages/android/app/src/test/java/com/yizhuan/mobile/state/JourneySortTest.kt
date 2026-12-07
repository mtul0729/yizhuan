package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.JourneyViewHeaderDto
import com.yizhuan.mobile.data.OnlineAvailabilityDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.OnlinePunctualityDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.data.onlineLegKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class JourneySortTest {
    private val travelDate = "2026-12-06"

    @Test
    fun `sorts every field ascending and descending`() {
        val views = listOf(
            view("A", firstDep = 600, arrival = 720, duration = 120, transfers = 1, ride = 100, wait = 20, highSpeed = 1),
            view("B", firstDep = 480, arrival = 900, duration = 420, transfers = 0, ride = 360, wait = 60, highSpeed = 2),
            view("C", firstDep = 540, arrival = 1_260, duration = 720, transfers = 2, ride = 600, wait = 120, highSpeed = 0),
        )
        val online = mapOf(
            online("A", price = 300.0),
            online("B", price = 100.0),
            online("C", price = 200.0),
        )

        val expected = mapOf(
            JourneySortField.Depart to listOf("B", "C", "A"),
            JourneySortField.Arrive to listOf("A", "B", "C"),
            JourneySortField.Duration to listOf("A", "B", "C"),
            JourneySortField.Price to listOf("B", "C", "A"),
            JourneySortField.Transfers to listOf("B", "A", "C"),
            JourneySortField.Ride to listOf("A", "B", "C"),
            JourneySortField.Wait to listOf("A", "B", "C"),
            JourneySortField.HighSpeed to listOf("C", "A", "B"),
        )

        expected.forEach { (field, ascending) ->
            assertEquals(
                field.name,
                ascending,
                codes(sortJourneyViews(views, online, JourneySort(field))),
            )
            assertEquals(
                field.name,
                ascending.reversed(),
                codes(
                    sortJourneyViews(
                        views,
                        online,
                        JourneySort(field, JourneySortDirection.Desc),
                    ),
                ),
            )
        }
    }

    @Test
    fun `arrival uses absolute minutes across midnight`() {
        val early = view("早", arrival = 600, arriveText = "10:00")
        val nextDay = view("跨日", arrival = 1_500, arriveText = "01:00")

        assertEquals(
            listOf("早", "跨日"),
            codes(sortJourneyViews(listOf(nextDay, early), emptyMap(), JourneySort(JourneySortField.Arrive))),
        )
        assertEquals(
            listOf("跨日", "早"),
            codes(
                sortJourneyViews(
                    listOf(early, nextDay),
                    emptyMap(),
                    JourneySort(JourneySortField.Arrive, JourneySortDirection.Desc),
                ),
            ),
        )
    }

    @Test
    fun `unknown price stays last in both directions`() {
        val views = listOf(view("甲"), view("乙"), view("丙"))
        val online = mapOf(
            online("甲", price = 100.0),
            online("丙", price = 200.0),
        )

        assertEquals(
            listOf("甲", "丙", "乙"),
            codes(sortJourneyViews(views, online, JourneySort(JourneySortField.Price))),
        )
        assertEquals(
            listOf("丙", "甲", "乙"),
            codes(
                sortJourneyViews(
                    views,
                    online,
                    JourneySort(JourneySortField.Price, JourneySortDirection.Desc),
                ),
            ),
        )
    }

    @Test
    fun `price total requires a known lowest available price for every leg`() {
        val twoLegs = view(
            "G1",
            lines = listOf(
                leg("G1", "甲", "乙"),
                JourneyLineDto.Wait(20),
                leg("G2", "乙", "丙"),
                JourneyLineDto.Arrive("丙", 600, "10:00"),
            ),
        )
        val bothKnown = mapOf(
            online("G1", price = 100.0, from = "甲", to = "乙"),
            online("G2", price = 80.5, from = "乙", to = "丙"),
        )
        val oneMissing = mapOf(
            online("G1", price = 100.0, from = "甲", to = "乙"),
        )
        val soldOut = mapOf(
            online("G1", price = 100.0, from = "甲", to = "乙"),
            online("G2", price = 80.5, count = "无", from = "乙", to = "丙"),
        )

        assertEquals(180.5, planTotalPrice(twoLegs, bothKnown)!!, 0.001)
        assertNull(planTotalPrice(twoLegs, oneMissing))
        assertNull(planTotalPrice(twoLegs, soldOut))
    }

    @Test
    fun `stable ties keep original order`() {
        val views = listOf(view("甲"), view("乙"), view("丙"))

        assertEquals(
            listOf("甲", "乙", "丙"),
            codes(sortJourneyViews(views, emptyMap(), JourneySort(JourneySortField.Duration))),
        )
    }

    @Test
    fun `direction text follows field semantics`() {
        assertEquals("早→晚", journeySortDirectionText(JourneySortField.Depart, JourneySortDirection.Asc))
        assertEquals("晚→早", journeySortDirectionText(JourneySortField.Arrive, JourneySortDirection.Desc))
        assertEquals("短→长", journeySortDirectionText(JourneySortField.Wait, JourneySortDirection.Asc))
        assertEquals("长→短", journeySortDirectionText(JourneySortField.Duration, JourneySortDirection.Desc))
        assertEquals("低→高", journeySortDirectionText(JourneySortField.Price, JourneySortDirection.Asc))
        assertEquals("多→少", journeySortDirectionText(JourneySortField.Transfers, JourneySortDirection.Desc))
    }

    private fun codes(views: List<JourneyViewDto>): List<String> =
        views.map { view -> (view.lines.first { it is JourneyLineDto.Leg } as JourneyLineDto.Leg).leg.trainCode }

    private fun view(
        code: String,
        firstDep: Int = 480,
        arrival: Int = 600,
        duration: Int = 120,
        transfers: Int = 0,
        ride: Int = 120,
        wait: Int = 20,
        highSpeed: Int = 1,
        arriveText: String = "10:00",
        lines: List<JourneyLineDto> = listOf(
            leg(code, "甲", "乙"),
            JourneyLineDto.Wait(wait),
            JourneyLineDto.Arrive("乙", arrival, arriveText),
        ),
    ): JourneyViewDto = JourneyViewDto(
        index = 0,
        signature = "$code@$travelDate",
        header = JourneyViewHeaderDto(
            text = "",
            durationMinutes = duration,
            durationText = "",
            spanDays = 0,
            transferCount = transfers,
            highSpeedLegs = highSpeed,
            cityLegCount = 0,
            rideMinutes = ride,
            rideText = "",
        ),
        lines = lines,
        firstDep = firstDep,
        arrival = arrival,
        departText = "08:00",
        arriveText = arriveText,
        durationMinutes = duration,
        transferCount = transfers,
        highSpeedLegs = highSpeed,
        tight = null,
        travelDate = travelDate,
    )

    private fun leg(
        code: String,
        from: String,
        to: String,
    ): JourneyLineDto.Leg = JourneyLineDto.Leg(
        JourneyLegDto(
            trainCode = code,
            serviceDate = travelDate,
            fromStation = from,
            toStation = to,
            departMinutes = 480,
            arriveMinutes = 600,
            departText = "08:00",
            arriveText = "10:00",
            durationMinutes = 120,
            durationText = "2小时",
            fromPlatform = "",
            toPlatform = "",
            onlineDate = travelDate,
        ),
    )

    private fun online(
        code: String,
        price: Double?,
        count: String = "有",
        from: String = "甲",
        to: String = "乙",
    ): Pair<String, LegOnlineUi> {
        val key = onlineLegKey(code, travelDate, from, to)
        val result = OnlineEnhancementDto(
            train = code,
            date = travelDate,
            fetchedAt = "",
            availability = OnlineAvailabilityDto(
                status = "ok",
                from = from,
                to = to,
                reason = "",
                exchange = null,
                items = listOf(
                    OnlineSeatDto(seat = "二等座", count = count, price = price, discount = null),
                ),
                message = "",
            ),
            punctuality = OnlinePunctualityDto(
                status = "",
                delayMinutes = null,
                expectedTime = "",
                expectedKind = "",
                estimated = null,
                message = "",
            ),
            warnings = emptyList(),
        )
        return key to LegOnlineUi(status = OnlineStatus.Loaded, result = result)
    }
}

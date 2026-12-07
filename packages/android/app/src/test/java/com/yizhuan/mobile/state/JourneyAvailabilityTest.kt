package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.JourneyViewHeaderDto
import com.yizhuan.mobile.data.OnlineAvailabilityDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.OnlinePunctualityDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.data.TrainRunStatus
import com.yizhuan.mobile.data.onlineLegKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class JourneyAvailabilityTest {
    private val travelDate = "2026-12-06"

    @Test
    fun `available legs with missing price still count as available`() {
        val view = view(
            leg("G1", "甲", "乙"),
            leg("G2", "乙", "丙"),
        )
        val online = mapOf(
            online("G1", "甲", "乙", count = "有", price = null),
            online("G2", "乙", "丙", count = "12", price = null),
        )

        val summary = journeyOnlineSummary(view, online)

        assertEquals(JourneyAvailability.Available, summary.availability)
        assertTrue(summary.verified)
        assertEquals(2, summary.availableLegs)
    }

    @Test
    fun `partial and sold out plans stay distinct from unverified`() {
        val view = view(
            leg("G1", "甲", "乙"),
            leg("G2", "乙", "丙"),
        )
        val partial = mapOf(
            online("G1", "甲", "乙", count = "有"),
            online("G2", "乙", "丙", count = "无"),
        )
        val soldOut = mapOf(
            online("G1", "甲", "乙", count = "无"),
            online("G2", "乙", "丙", count = "0"),
        )

        assertEquals(
            JourneyAvailability.Partial,
            journeyOnlineSummary(view, partial).availability,
        )
        assertEquals(
            JourneyAvailability.SoldOut,
            journeyOnlineSummary(view, soldOut).availability,
        )
        assertEquals(
            JourneyAvailability.Unverified,
            journeyOnlineSummary(view, emptyMap()).availability,
        )
        assertFalse(journeyOnlineSummary(view, emptyMap()).verified)
    }

    @Test
    fun `loading and failed legs are not treated as sold out`() {
        val view = view(
            leg("G1", "甲", "乙"),
            leg("G2", "乙", "丙"),
        )
        val loading = mapOf(
            online("G1", "甲", "乙", count = "无").first to
                LegOnlineUi(OnlineStatus.Loading),
        )
        val failed = mapOf(
            online("G1", "甲", "乙", count = "无").first to
                LegOnlineUi(OnlineStatus.Failed, error = "网络错误"),
            online("G2", "乙", "丙", count = "有"),
        )
        val unavailable = mapOf(
            online("G1", "甲", "乙", count = "无"),
            online("G2", "乙", "丙", count = "有").first to
                LegOnlineUi(
                    OnlineStatus.Loaded,
                    result = result("G2", "乙", "丙", count = "有", status = "unavailable"),
                ),
        )

        assertEquals(
            JourneyAvailability.Unverified,
            journeyOnlineSummary(view, loading).availability,
        )
        assertEquals(
            JourneyAvailability.Failed,
            journeyOnlineSummary(view, failed).availability,
        )
        assertEquals(
            JourneyAvailability.Failed,
            journeyOnlineSummary(view, unavailable).availability,
        )
    }

    @Test
    fun `cross day legs use the online date key`() {
        val view = view(
            leg("G1", "甲", "乙", onlineDate = "2026-12-07"),
        )
        val key = onlineLegKey("G1", "2026-12-07", "甲", "乙")
        val online = mapOf(
            key to LegOnlineUi(
                OnlineStatus.Loaded,
                result("G1", "甲", "乙", count = "有", date = "2026-12-07"),
            ),
        )

        assertEquals(
            JourneyAvailability.Available,
            journeyOnlineSummary(view, online).availability,
        )
    }

    @Test
    fun `filters to fully available journeys only`() {
        val available = view(leg("G1", "甲", "乙"))
        val partial = view(
            leg("G2", "甲", "乙"),
            leg("G3", "乙", "丙"),
        )
        val online = mapOf(
            online("G1", "甲", "乙", count = "有"),
            online("G2", "甲", "乙", count = "有"),
            online("G3", "乙", "丙", count = "无"),
        )

        assertEquals(
            listOf("G1"),
            filterJourneysByAvailability(listOf(available, partial), online)
                .map { (it.lines.first() as JourneyLineDto.Leg).leg.trainCode },
        )
    }

    @Test
    fun `confirmed stopped leg marks the journey as not running`() {
        val view = view(leg("C6902", "电白", "广州南"))
        val online = mapOf(
            online(
                "C6902",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Stopped,
            ),
        )

        assertEquals(
            JourneyAvailability.NotRunning,
            journeyOnlineSummary(view, online).availability,
        )
    }

    @Test
    fun `running without tickets is not counted as a query failure`() {
        val view = view(leg("C6902", "电白", "广州南"))
        val online = mapOf(
            online(
                "C6902",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Running,
            ),
        )

        val summary = journeyOnlineSummary(view, online)
        val stats = journeyAvailabilityStats(listOf(view), online)

        assertEquals(JourneyAvailability.NoTickets, summary.availability)
        assertFalse(summary.verified)
        assertEquals(1, stats.noTicketsJourneys)
        assertEquals(0, stats.failedJourneys)
    }

    @Test
    fun `unknown run status keeps the leg as failed`() {
        val view = view(leg("C6902", "电白", "广州南"))
        val online = mapOf(
            online(
                "C6902",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Unknown,
            ),
        )

        assertEquals(
            JourneyAvailability.Failed,
            journeyOnlineSummary(view, online).availability,
        )
    }

    @Test
    fun `filters confirmed not running journeys but keeps unknown and no tickets`() {
        val stopped = view(leg("C6902", "电白", "广州南"))
        val noTickets = view(leg("C6906", "电白", "广州南"))
        val unknown = view(leg("C6914", "电白", "广州南"))
        val online = mapOf(
            online(
                "C6902",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Stopped,
            ),
            online(
                "C6906",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Running,
            ),
            online(
                "C6914",
                "电白",
                "广州南",
                count = "",
                status = "unavailable",
                reason = "notFound",
                runStatus = TrainRunStatus.Unknown,
            ),
        )

        val remaining = filterNotRunningJourneys(
            listOf(stopped, noTickets, unknown),
            online,
        )

        assertEquals(
            listOf("C6906", "C6914"),
            remaining.map { (it.lines.first() as JourneyLineDto.Leg).leg.trainCode },
        )
    }

    private fun view(vararg legs: JourneyLegDto): JourneyViewDto {
        val lines = legs.map { JourneyLineDto.Leg(it) } +
            JourneyLineDto.Arrive("终点", 600, "10:00")
        return JourneyViewDto(
            index = 0,
            signature = legs.joinToString(";") { it.trainCode },
            header = JourneyViewHeaderDto(
                text = "",
                durationMinutes = 120,
                durationText = "",
                spanDays = 0,
                transferCount = legs.size - 1,
                highSpeedLegs = legs.size,
                cityLegCount = 0,
                rideMinutes = 120,
                rideText = "",
            ),
            lines = lines,
            firstDep = 480,
            arrival = 600,
            departText = "08:00",
            arriveText = "10:00",
            durationMinutes = 120,
            transferCount = legs.size - 1,
            highSpeedLegs = legs.size,
            tight = null,
            travelDate = travelDate,
        )
    }

    private fun leg(
        code: String,
        from: String,
        to: String,
        onlineDate: String = travelDate,
    ): JourneyLegDto = JourneyLegDto(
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
        onlineDate = onlineDate,
    )

    private fun online(
        code: String,
        from: String,
        to: String,
        count: String,
        price: Double? = 100.0,
        date: String = travelDate,
        status: String = "ok",
        reason: String = "",
        runStatus: String = "",
    ): Pair<String, LegOnlineUi> = onlineLegKey(code, date, from, to) to
        LegOnlineUi(
            status = OnlineStatus.Loaded,
            result = result(code, from, to, count, price, date, status, reason),
            runStatus = runStatus,
        )

    private fun result(
        code: String,
        from: String,
        to: String,
        count: String,
        price: Double? = 100.0,
        date: String = travelDate,
        status: String = "ok",
        reason: String = "",
    ): OnlineEnhancementDto = OnlineEnhancementDto(
        train = code,
        date = date,
        fetchedAt = "",
        availability = OnlineAvailabilityDto(
            status = status,
            from = from,
            to = to,
            reason = reason,
            exchange = null,
            items = listOf(OnlineSeatDto("二等座", count, price, null)),
            message = "",
        ),
        punctuality = OnlinePunctualityDto("", null, "", "", null, ""),
        warnings = emptyList(),
    )
}

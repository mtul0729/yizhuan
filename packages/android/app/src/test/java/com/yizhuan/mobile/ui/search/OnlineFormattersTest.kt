package com.yizhuan.mobile.ui.search

import com.yizhuan.mobile.data.OnlineAvailabilityDto
import com.yizhuan.mobile.data.OnlinePunctualityDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.data.TrainRunStatus
import com.yizhuan.mobile.data.isSeatAvailable
import java.util.TimeZone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OnlineFormattersTest {
    @Test
    fun `seat availability follows server stock rules`() {
        assertTrue(seat(count = "有").isSeatAvailable())
        assertTrue(seat(count = "充足").isSeatAvailable())
        assertTrue(seat(count = "12").isSeatAvailable())
        assertFalse(seat(count = "0").isSeatAvailable())
        assertFalse(seat(count = "").isSeatAvailable())
        assertFalse(seat(count = "无").isSeatAvailable())
        assertFalse(seat(count = "--").isSeatAvailable())
        assertFalse(seat(count = "候补").isSeatAvailable())
    }

    @Test
    fun `seat count uses short readable labels`() {
        assertEquals("有票", seat(count = "有").countLabel())
        assertEquals("无票", seat(count = "无").countLabel())
        assertEquals("12 张", seat(count = "12").countLabel())
        assertEquals("待定", seat(count = "").countLabel())
        assertEquals("待定", seat(count = "--").countLabel())
        assertEquals("候补", seat(count = "候补").countLabel())
    }

    @Test
    fun `seat price keeps fare and discount`() {
        assertEquals("¥553", seat(count = "有", price = 553.0).priceLabel())
        assertEquals(
            "¥553 · 7.6折",
            seat(count = "有", price = 553.0, discount = 7.6).priceLabel(),
        )
        assertEquals("¥933.5", seat(count = "3", price = 933.5).priceLabel())
        assertEquals("票价未出", seat(count = "有").priceLabel())
    }

    @Test
    fun `availability presentation distinguishes stock states`() {
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Available, "有票"),
            availability(items = listOf(seat(count = "有"), seat(count = "12")))
                .presentation(),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Partial, "部分有票"),
            availability(items = listOf(seat(count = "有"), seat(count = "无")))
                .presentation(),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.SoldOut, "已售罄"),
            availability(items = listOf(seat(count = "无"), seat(count = "候补")))
                .presentation(),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Empty, "无席别"),
            availability().presentation(),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Unavailable, "暂不可用"),
            availability(status = "error", message = "查询超时").presentation(),
        )
    }

    @Test
    fun `not found distinguishes running from stopped trains`() {
        val notFound = availability(
            status = "unavailable",
            reason = "notFound",
            message = "该日期未查到本次列车余票信息",
        )

        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Empty, "可能未开售"),
            notFound.presentation(runStatus = TrainRunStatus.Running),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Unavailable, "当日未开行"),
            notFound.presentation(runStatus = TrainRunStatus.Stopped),
        )
        assertEquals(
            AvailabilityPresentation(AvailabilityTone.Unavailable, "暂不可用"),
            notFound.presentation(runStatus = TrainRunStatus.Unknown),
        )
    }

    @Test
    fun `punctuality summary stays compact`() {
        assertEquals("正点", punctuality(delayMinutes = 0).compactSummary())
        assertEquals("晚点 12 分钟", punctuality(delayMinutes = 12).compactSummary())
        assertEquals(
            "预计 10:40 到达",
            punctuality(
                delayMinutes = null,
                expectedTime = "10:40",
                expectedKind = "arrive",
                estimated = true,
            ).compactSummary(),
        )
        assertEquals(
            "查询超时",
            punctuality(status = "error", message = "查询超时").compactSummary(),
        )
        assertEquals(
            "暂无数据",
            punctuality(status = "error", message = "").compactSummary(),
        )
    }

    @Test
    fun `fetched time converts utc to local short form`() {
        assertEquals(
            "12-07 11:30",
            formatOnlineFetchedAt(
                "2026-12-07T03:30:10.213Z",
                TimeZone.getTimeZone("Asia/Shanghai"),
            ),
        )
        assertEquals(
            "12-07 10:30",
            formatOnlineFetchedAt("2026-12-07 10:30:00"),
        )
        assertEquals("", formatOnlineFetchedAt(""))
        assertEquals("not a time", formatOnlineFetchedAt("not a time"))
    }

    private fun seat(
        count: String,
        seat: String = "二等座",
        price: Double? = null,
        discount: Double? = null,
    ): OnlineSeatDto = OnlineSeatDto(
        seat = seat,
        count = count,
        price = price,
        discount = discount,
    )

    private fun availability(
        status: String = "ok",
        items: List<OnlineSeatDto> = emptyList(),
        reason: String = "",
        message: String = "",
    ): OnlineAvailabilityDto = OnlineAvailabilityDto(
        status = status,
        from = "北京南",
        to = "上海虹桥",
        reason = reason,
        exchange = null,
        items = items,
        message = message,
    )

    private fun punctuality(
        status: String = "ok",
        delayMinutes: Long? = null,
        expectedTime: String = "",
        expectedKind: String = "",
        estimated: Boolean? = null,
        message: String = "",
    ): OnlinePunctualityDto = OnlinePunctualityDto(
        status = status,
        delayMinutes = delayMinutes,
        expectedTime = expectedTime,
        expectedKind = expectedKind,
        estimated = estimated,
        message = message,
    )
}

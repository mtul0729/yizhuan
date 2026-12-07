package com.yizhuan.mobile.data

import org.json.JSONException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class OnlineDtoTest {
    @Test
    fun `parses availability fares and punctuality`() {
        val result = OnlineEnhancementDto.parse(
            """
            {
              "train": "G1",
              "date": "2026-12-07",
              "fetchedAt": "2026-12-07 10:30:00",
              "availability": {
                "status": "ok",
                "from": "北京南",
                "to": "上海虹桥",
                "exchange": true,
                "items": [
                  {"seat": "二等座", "count": "有", "price": 553, "discount": 9.5},
                  {"seat": "一等座", "count": "3", "price": 933.5}
                ]
              },
              "punctuality": {
                "status": "ok",
                "delayMinutes": 12
              },
              "warnings": ["票价未查询：超时"]
            }
            """.trimIndent(),
        )

        assertEquals("G1", result.train)
        assertEquals("2026-12-07 10:30:00", result.fetchedAt)
        assertEquals("二等座 有 ¥553 9.5折 · 一等座 3 ¥933.5 · 可积分兑换", result.availability.summary())
        assertEquals("晚点 12 分钟", result.punctuality.summary())
        assertEquals(listOf("票价未查询：超时"), result.warnings)
    }

    @Test
    fun `degrades to upstream message when availability is unavailable`() {
        val result = OnlineEnhancementDto.parse(
            """
            {
              "train": "G2",
              "date": "2026-12-07",
              "fetchedAt": "2026-12-07 10:31:00",
              "availability": {"status": "unavailable", "message": "未配置在线来源"},
              "punctuality": {"status": "ok", "expectedTime": "10:40", "expectedKind": "arrive", "estimated": true}
            }
            """.trimIndent(),
        )

        assertEquals("未配置在线来源", result.availability.summary())
        assertEquals("预计 10:40 到达", result.punctuality.summary())
        assertTrue(result.warnings.isEmpty())
    }

    @Test
    fun `rejects malformed payload`() {
        assertThrows(JSONException::class.java) {
            OnlineEnhancementDto.parse("not-json")
        }
    }

    @Test
    fun `parses train run status payload`() {
        val running = TrainRunStatusDto.parse("""{"status":"running"}""")
        val stopped = TrainRunStatusDto.parse("""{"status":"stopped"}""")
        val unknown = TrainRunStatusDto.parse("""{"status":"unknown"}""")

        assertTrue(running.isRunning)
        assertTrue(stopped.isStopped)
        assertEquals(TrainRunStatus.Unknown, unknown.status)
    }

    @Test
    fun `leg key includes all query dimensions`() {
        assertEquals(
            "G1\u00012026-12-07\u0001北京南\u0001上海虹桥",
            onlineLegKey("G1", "2026-12-07", "北京南", "上海虹桥"),
        )
        assertTrue(
            onlineLegKey("G1", "2026-12-07", "北京南", "上海虹桥") !=
                onlineLegKey("G1", "2026-12-08", "北京南", "上海虹桥"),
        )
    }
}

package com.yizhuan.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class StationSuggestionTest {
    @Test
    fun parsesStationAndCitySuggestions() {
        val rows = parseStationSuggestions(
            """
            [
              {"name":"北京","kind":"city","stationCount":3,
               "stations":["北京南","北京北","北京朝阳"]},
              {"name":"北京南","kind":"station","stationCount":1,
               "stations":["北京南"]}
            ]
            """.trimIndent(),
        )

        assertEquals(2, rows.size)
        assertEquals("北京", rows[0].name)
        assertEquals(true, rows[0].isCity)
        assertEquals(3, rows[0].stationCount)
        assertEquals(listOf("北京南", "北京北", "北京朝阳"), rows[0].stations)
        assertEquals(false, rows[1].isCity)
    }

    @Test
    fun skipsMalformedEntries() {
        val rows = parseStationSuggestions(
            """[{"name":""},{"kind":"station"},{},{"name":"上海虹桥"}]""",
        )

        assertEquals(1, rows.size)
        assertEquals("上海虹桥", rows.single().name)
        assertEquals(1, rows.single().stationCount)
    }

    @Test
    fun compositionDoesNotTriggerLookup() {
        assertNull(stationQuery("bei", composing = true))
        assertEquals("北京", stationQuery(" 北京 ", composing = false))
        assertEquals("", stationQuery("  ", composing = false))
    }
}

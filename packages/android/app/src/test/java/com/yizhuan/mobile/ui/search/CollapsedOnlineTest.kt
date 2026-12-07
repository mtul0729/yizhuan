package com.yizhuan.mobile.ui.search

import org.junit.Assert.assertEquals
import org.junit.Test

class CollapsedOnlineTest {
    @Test
    fun `toggling a key adds then removes only that key`() {
        val first = toggleCollapsedKey(emptySet(), "G1|2026-12-06|北京南|杭州东")
        val second = toggleCollapsedKey(first, "G2|2026-12-06|杭州东|上海虹桥")

        assertEquals(
            setOf("G1|2026-12-06|北京南|杭州东", "G2|2026-12-06|杭州东|上海虹桥"),
            second,
        )
        assertEquals(
            setOf("G2|2026-12-06|杭州东|上海虹桥"),
            toggleCollapsedKey(second, "G1|2026-12-06|北京南|杭州东"),
        )
    }
}

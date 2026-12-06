package com.yizhuan.mobile.state

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SearchFormTest {
    @Test
    fun addCandidateTrimsAndKeepsOrder() {
        val mutation = addCandidate(listOf("北京南"), " 北京北 ")

        assertNull(mutation.error)
        assertEquals(listOf("北京南", "北京北"), mutation.candidates)
    }

    @Test
    fun addCandidateRejectsEmptyDuplicateAndFifthName() {
        assertEquals("候选名称不能为空。", addCandidate(emptyList(), "  ").error)
        assertEquals(
            "“北京南”已在候选中。",
            addCandidate(listOf("北京南"), "北京南").error,
        )
        assertEquals(
            "每侧最多 4 个候选名称。",
            addCandidate(listOf("北京南", "北京北", "北京", "天津"), "上海").error,
        )
    }

    @Test
    fun swapPreservesCandidateOrder() {
        val (origin, destination) = swapCandidates(
            listOf("北京南", "北京北"),
            listOf("上海虹桥", "上海"),
        )

        assertEquals(listOf("上海虹桥", "上海"), origin)
        assertEquals(listOf("北京南", "北京北"), destination)
        assertEquals(
            listOf("北京北"),
            dropCandidate(listOf("北京南", "北京北"), "北京南"),
        )
    }

    @Test
    fun sendsCandidateArrayOnlyWhenThereAreMultipleNames() {
        assertNull(candidatesForRequest(listOf("北京南")))
        assertEquals(
            listOf("北京南", "北京北"),
            candidatesForRequest(listOf("北京南", "北京北")),
        )
    }

    @Test
    fun validateCandidatesMirrorsServerRules() {
        assertEquals("请选择出发站。", validateCandidates(emptyList(), "出发站"))
        assertEquals(
            "出发站最多 4 个候选名称。",
            validateCandidates(listOf("a", "b", "c", "d", "e"), "出发站"),
        )
        assertEquals(
            "目的站存在重复名称。",
            validateCandidates(listOf("上海虹桥", "上海虹桥"), "目的站"),
        )
        assertNull(validateCandidates(listOf("北京南", "北京北"), "出发站"))
    }
}

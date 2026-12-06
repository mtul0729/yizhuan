package com.yizhuan.mobile.state

import androidx.lifecycle.SavedStateHandle
import org.junit.Assert.assertEquals
import org.junit.Test

class SearchFormSavedStateTest {
    @Test
    fun persistsAndRestoresTheWholeForm() {
        val handle = SavedStateHandle()
        val form = AppUiState(
            originCandidates = listOf("北京南", "北京北"),
            destinationCandidates = listOf("上海虹桥"),
            date = "2026-12-06",
            minTransferMinutes = 30,
        )

        SearchFormSavedState(handle).persist(form)
        val restored = SearchFormSavedState(handle).restore()

        assertEquals(listOf("北京南", "北京北"), restored.originCandidates)
        assertEquals(listOf("上海虹桥"), restored.destinationCandidates)
        assertEquals("2026-12-06", restored.date)
        assertEquals(30, restored.minTransferMinutes)
    }

    @Test
    fun restoreClampsAndDeduplicatesCandidates() {
        val handle = SavedStateHandle()
        val form = AppUiState(
            originCandidates = listOf("北京南", " 北京南 ", "北京北", "北京", "天津"),
            destinationCandidates = listOf("上海虹桥"),
            minTransferMinutes = 0,
        )

        SearchFormSavedState(handle).persist(form)
        val restored = SearchFormSavedState(handle).restore()

        assertEquals(listOf("北京南", "北京北", "北京", "天津"), restored.originCandidates)
        assertEquals(5, restored.minTransferMinutes)
    }
}

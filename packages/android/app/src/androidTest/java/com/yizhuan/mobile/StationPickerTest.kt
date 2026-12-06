package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.state.StationPickerUi
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.ui.search.StationPickerScreen
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class StationPickerTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val beijing = StationSuggestion(
        name = "北京",
        kind = "city",
        stationCount = 3,
        stations = listOf("北京南", "北京北", "北京朝阳"),
    )

    @Test
    fun expandsCityAndSelectsStation() {
        var picked = emptyList<String>()
        composeRule.setContent {
            var expanded by remember { mutableStateOf(emptySet<String>()) }
            var draft by remember { mutableStateOf(emptyList<String>()) }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = draft,
                        draftCandidates = draft,
                        query = "北京",
                        suggestions = listOf(beijing),
                        expandedCities = expanded,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = {
                        draft = draft + it
                        picked = draft
                    },
                    onCitySelect = {},
                    onToggleCity = { city ->
                        expanded = if (city in expanded) expanded - city else expanded + city
                    },
                    onRemoveCandidate = { draft = draft - it },
                    onClear = { draft = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithText("城市 · 含 3 站").assertIsDisplayed()
        composeRule.onNodeWithText("展开").performClick()
        composeRule.onNodeWithText("北京南").assertIsDisplayed().performClick()
        assertEquals(listOf("北京南"), picked)
        composeRule.onNodeWithText("已选 1/4").assertIsDisplayed()
    }

    @Test
    fun addsCityAsDraftCandidate() {
        var draft = emptyList<String>()
        composeRule.setContent {
            var candidates by remember { mutableStateOf(emptyList<String>()) }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = candidates,
                        draftCandidates = candidates,
                        query = "北京",
                        suggestions = listOf(beijing),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = {},
                    onCitySelect = {
                        candidates = candidates + it
                        draft = candidates
                    },
                    onToggleCity = {},
                    onRemoveCandidate = { candidates = candidates - it },
                    onClear = { candidates = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithText("加入").performClick()
        assertEquals(listOf("北京"), draft)
        composeRule.onNodeWithText("已加入").assertIsDisplayed()
    }

    @Test
    fun completeIsDisabledUntilDraftHasCandidate() {
        var completed = false
        var picked = ""
        composeRule.setContent {
            var candidates by remember { mutableStateOf(emptyList<String>()) }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.To,
                        initialCandidates = candidates,
                        draftCandidates = candidates,
                        recent = listOf("上海虹桥"),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = {
                        picked = it
                        candidates = candidates + it
                    },
                    onCitySelect = {},
                    onToggleCity = {},
                    onRemoveCandidate = { candidates = candidates - it },
                    onClear = { candidates = emptyList() },
                    onComplete = { completed = true },
                )
            }
        }

        composeRule.onNodeWithTag("station-picker-complete").assertIsNotEnabled()
        composeRule.onNodeWithText("上海虹桥").performClick()
        composeRule.onNodeWithTag("station-picker-complete").assertIsEnabled().performClick()
        assertEquals("上海虹桥", picked)
        assertTrue(completed)
    }

    @Test
    fun removesCandidateFromTray() {
        var candidates by mutableStateOf(listOf("北京南"))
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf("北京南"),
                        draftCandidates = candidates,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = {},
                    onCitySelect = {},
                    onToggleCity = {},
                    onRemoveCandidate = { candidates = candidates - it },
                    onClear = { candidates = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithContentDescription("移除候选北京南").performClick()
        composeRule.onNodeWithText("已选 0/4").assertIsDisplayed()
        composeRule.onNodeWithText("至少选择 1 个").assertIsDisplayed()
    }

    @Test
    fun discardPromptKeepsDraftUntilConfirmed() {
        var discarded = false
        var stayed = false
        var discardPrompt by mutableStateOf(true)
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf("北京南"),
                        draftCandidates = listOf("北京南", "北京北"),
                        discardPrompt = discardPrompt,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = {},
                    onCitySelect = {},
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                    onCancelDiscard = {
                        stayed = true
                        discardPrompt = false
                    },
                    onConfirmDiscard = { discarded = true },
                )
            }
        }

        composeRule.onNodeWithText("放弃本次修改？").assertIsDisplayed()
        composeRule.onNodeWithText("继续选择").performClick()
        assertTrue(stayed)
        assertTrue(!discarded)
        composeRule.onNodeWithText("继续选择").assertDoesNotExist()
    }
}

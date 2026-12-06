package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.state.StationPickerUi
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.ui.search.StationPickerSheet
import org.junit.Assert.assertEquals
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
        var picked = ""
        composeRule.setContent {
            var expanded by remember { mutableStateOf(emptySet<String>()) }
            MaterialTheme {
                StationPickerSheet(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        query = "北京",
                        suggestions = listOf(beijing),
                        expandedCities = expanded,
                    ),
                    selectedFrom = "",
                    selectedTo = "",
                    onDismiss = {},
                    onQueryChanged = {},
                    onSuggestionClick = { picked = it.name },
                    onStationSelect = { picked = it },
                    onCitySelect = { picked = it },
                    onToggleCity = { city ->
                        expanded = if (city in expanded) expanded - city else expanded + city
                    },
                )
            }
        }

        composeRule.onNodeWithText("含 3 站").assertIsDisplayed()
        composeRule.onNodeWithTag("suggestion-北京").assertHeightIsAtLeast(48.dp)
        composeRule.onNodeWithText("展开").performClick()
        composeRule.onNodeWithText("北京南").assertIsDisplayed().performClick()
        assertEquals("北京南", picked)
    }

    @Test
    fun addsCityAsCandidate() {
        var picked = ""
        composeRule.setContent {
            MaterialTheme {
                StationPickerSheet(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        query = "北京",
                        suggestions = listOf(beijing),
                    ),
                    selectedFrom = "",
                    selectedTo = "",
                    onDismiss = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = { picked = it },
                    onCitySelect = { picked = it },
                    onToggleCity = {},
                )
            }
        }

        composeRule.onNodeWithText("加入候选").performClick()
        assertEquals("北京", picked)
    }

    @Test
    fun marksSelectedStationAndRecentChoice() {
        var picked = ""
        composeRule.setContent {
            MaterialTheme {
                StationPickerSheet(
                    picker = StationPickerUi(
                        target = StationTarget.To,
                        query = "上海",
                        suggestions = listOf(
                            StationSuggestion(
                                name = "上海虹桥",
                                kind = "station",
                                stationCount = 1,
                                stations = listOf("上海虹桥"),
                            ),
                        ),
                        recent = listOf("上海虹桥"),
                    ),
                    selectedFrom = "",
                    selectedTo = "上海虹桥",
                    onDismiss = {},
                    onQueryChanged = {},
                    onSuggestionClick = { picked = it.name },
                    onStationSelect = { picked = it },
                    onCitySelect = {},
                    onToggleCity = {},
                )
            }
        }

        composeRule.onAllNodesWithText("已选").onFirst().assertIsDisplayed()
        composeRule.onNodeWithText("上海虹桥").performClick()
        assertEquals("上海虹桥", picked)
    }

    @Test
    fun recentStationsAreShownBeforeTyping() {
        var picked = ""
        composeRule.setContent {
            MaterialTheme {
                StationPickerSheet(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        recent = listOf("北京南", "上海虹桥"),
                    ),
                    selectedFrom = "",
                    selectedTo = "",
                    onDismiss = {},
                    onQueryChanged = {},
                    onSuggestionClick = {},
                    onStationSelect = { picked = it },
                    onCitySelect = {},
                    onToggleCity = {},
                )
            }
        }

        composeRule.onNodeWithText("最近使用").assertIsDisplayed()
        composeRule.onNodeWithText("北京南").performClick()
        assertEquals("北京南", picked)
    }
}

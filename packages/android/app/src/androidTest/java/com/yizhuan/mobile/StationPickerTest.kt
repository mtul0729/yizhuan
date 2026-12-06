package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.FontScale
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.then
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.state.CANDIDATE_KIND_CITY
import com.yizhuan.mobile.state.StationCandidate
import com.yizhuan.mobile.state.StationPickerUi
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.state.stationCandidate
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
    private val beijingCandidate = StationCandidate(
        name = "北京",
        kind = CANDIDATE_KIND_CITY,
        stationCount = 3,
        stations = listOf("北京南", "北京北", "北京朝阳"),
    )
    private val beijingStation = StationSuggestion(
        name = "北京",
        kind = "station",
        stationCount = 1,
        stations = emptyList(),
    )

    @Test
    fun expandsCityAndSelectsStation() {
        var picked = emptyList<StationCandidate>()
        composeRule.setContent {
            var expanded by remember { mutableStateOf(emptySet<String>()) }
            var draft by remember { mutableStateOf(emptyList<StationCandidate>()) }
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
                    onSuggestionToggle = {},
                    onStationToggle = {
                        draft = draft + stationCandidate(it)
                        picked = draft
                    },
                    onToggleCity = { city ->
                        expanded = if (city in expanded) expanded - city else expanded + city
                    },
                    onRemoveCandidate = { name -> draft = draft.filterNot { it.name == name } },
                    onClear = { draft = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithText("城市 · 含 3 站").assertIsDisplayed()
        composeRule.onNodeWithText("展开").performClick()
        composeRule.onNodeWithText("北京南").assertIsDisplayed().performClick()
        assertEquals(listOf("北京南"), picked.map { it.name })
        composeRule.onNodeWithText("已选 1/4").assertIsDisplayed()
    }

    @Test
    fun cityRowTogglesCityWithoutExpanding() {
        composeRule.setContent {
            var expanded by remember { mutableStateOf(emptySet<String>()) }
            var candidates by remember { mutableStateOf(emptyList<StationCandidate>()) }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = candidates,
                        draftCandidates = candidates,
                        query = "北京",
                        suggestions = listOf(beijing),
                        expandedCities = expanded,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = { suggestion ->
                        candidates = if (candidates.any { it.name == suggestion.name }) {
                            candidates.filterNot { it.name == suggestion.name }
                        } else {
                            candidates + StationCandidate(
                                name = suggestion.name,
                                kind = CANDIDATE_KIND_CITY,
                                stationCount = suggestion.stationCount,
                                stations = suggestion.stations,
                            )
                        }
                    },
                    onStationToggle = {},
                    onToggleCity = { city ->
                        expanded = if (city in expanded) expanded - city else expanded + city
                    },
                    onRemoveCandidate = { name ->
                        candidates = candidates.filterNot { it.name == name }
                    },
                    onClear = { candidates = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithTag("suggestion-city-北京").performClick()
        composeRule.onNodeWithText("北京 · 3 站").assertIsDisplayed()
        composeRule.onNodeWithText("已加入").assertIsDisplayed()
        composeRule.onNodeWithText("北京南").assertDoesNotExist()
        composeRule.onNodeWithTag("suggestion-city-北京").performClick()
        composeRule.onNodeWithText("已选 0/4").assertIsDisplayed()
    }

    @Test
    fun coveredStationShowsIncludedAndCannotBeAddedAgain() {
        var stationToggles = 0
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf(beijingCandidate),
                        draftCandidates = listOf(beijingCandidate),
                        query = "北京",
                        suggestions = listOf(beijing),
                        expandedCities = setOf("北京"),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = { stationToggles += 1 },
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                )
            }
        }

        composeRule.onAllNodesWithText("已包含").assertCountEquals(3)
        composeRule.onNodeWithTag("city-station-北京-北京南").assertIsNotEnabled()
        assertEquals(0, stationToggles)
    }

    @Test
    fun cityAndSameNamedStationRemainDistinctRows() {
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf(beijingCandidate),
                        draftCandidates = listOf(beijingCandidate),
                        query = "北京",
                        suggestions = listOf(beijing, beijingStation),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = {},
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithTag("suggestion-city-北京").assertIsDisplayed()
        composeRule.onNodeWithTag("suggestion-station-北京")
            .assertIsEnabled()
            .assertTextEquals("北京")
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun trayAndCompleteStayVisibleAtTwoHundredPercentFontOnSmallScreen() {
        composeRule.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.FontScale(2f) then
                    DeviceConfigurationOverride.ForcedSize(DpSize(320.dp, 480.dp)),
            ) {
                MaterialTheme {
                    StationPickerScreen(
                        picker = StationPickerUi(
                            target = StationTarget.From,
                            initialCandidates = listOf(beijingCandidate),
                            draftCandidates = listOf(beijingCandidate),
                            query = "北京",
                            suggestions = listOf(beijing, beijingStation),
                        ),
                        onBack = {},
                        onQueryChanged = {},
                        onSuggestionToggle = {},
                        onStationToggle = {},
                        onToggleCity = {},
                        onRemoveCandidate = {},
                        onClear = {},
                        onComplete = {},
                    )
                }
            }
        }

        composeRule.onNodeWithTag("station-picker-screen").assertIsDisplayed()
        composeRule.onNodeWithText("已选 1/4").assertIsDisplayed()
        composeRule.onNodeWithTag("station-picker-complete").assertIsDisplayed()
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun pickerControlsStayVisibleInCompactLandscape() {
        composeRule.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.ForcedSize(DpSize(640.dp, 320.dp)),
            ) {
                MaterialTheme {
                    StationPickerScreen(
                        picker = StationPickerUi(
                            target = StationTarget.To,
                            initialCandidates = listOf(beijingCandidate),
                            draftCandidates = listOf(beijingCandidate),
                            query = "北京",
                            suggestions = listOf(beijing, beijingStation),
                        ),
                        onBack = {},
                        onQueryChanged = {},
                        onSuggestionToggle = {},
                        onStationToggle = {},
                        onToggleCity = {},
                        onRemoveCandidate = {},
                        onClear = {},
                        onComplete = {},
                    )
                }
            }
        }

        composeRule.onNodeWithText("返回").assertIsDisplayed()
        composeRule.onNodeWithTag("suggestion-city-北京").assertIsDisplayed()
        composeRule.onNodeWithText("已选 1/4").assertIsDisplayed()
        composeRule.onNodeWithTag("station-picker-complete").assertIsDisplayed()
    }

    @Test
    fun loadingKeepsPreviousSuggestionsVisible() {
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        query = "北",
                        suggestions = listOf(beijing, beijingStation),
                        suggesting = true,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = {},
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithText("正在查找车站…").assertIsDisplayed()
        composeRule.onNodeWithTag("suggestion-city-北京").assertIsDisplayed()
        composeRule.onNodeWithTag("suggestion-station-北京").assertIsDisplayed()
    }

    @Test
    fun recentStationAddsDirectlyToDraft() {
        composeRule.setContent {
            var draft by remember { mutableStateOf(emptyList<StationCandidate>()) }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        draftCandidates = draft,
                        recent = listOf("上海虹桥"),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = { draft = draft + stationCandidate(it) },
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithText("上海虹桥").performClick()
        composeRule.onNodeWithText("上海虹桥 · 已加入").assertIsDisplayed()
        composeRule.onNodeWithText("已选 1/4").assertIsDisplayed()
    }

    @Test
    fun emptySuggestionsExplainTheNextInput() {
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        query = "不存在的站",
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = {},
                    onToggleCity = {},
                    onRemoveCandidate = {},
                    onClear = {},
                    onComplete = {},
                )
            }
        }

        composeRule
            .onNodeWithText("没有找到匹配结果。试试输入城市名，或换一个更短的站名。")
            .assertIsDisplayed()
    }

    @Test
    fun addingCityKeepsExistingStationAndMarksItCovered() {
        composeRule.setContent {
            var candidates by remember {
                mutableStateOf(listOf(stationCandidate("北京南")))
            }
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf(stationCandidate("北京南")),
                        draftCandidates = candidates,
                        query = "北京",
                        suggestions = listOf(beijing),
                        expandedCities = setOf("北京"),
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = { suggestion ->
                        candidates = candidates + StationCandidate(
                            name = suggestion.name,
                            kind = CANDIDATE_KIND_CITY,
                            stationCount = suggestion.stationCount,
                            stations = suggestion.stations,
                        )
                    },
                    onStationToggle = {},
                    onToggleCity = {},
                    onRemoveCandidate = { name ->
                        candidates = candidates.filterNot { it.name == name }
                    },
                    onClear = { candidates = emptyList() },
                    onComplete = {},
                )
            }
        }

        composeRule.onNodeWithTag("suggestion-city-北京").performClick()
        composeRule.onNodeWithText("北京南 · 已含于北京").assertIsDisplayed()
        composeRule.onNodeWithText("北京 · 3 站").assertIsDisplayed()
        composeRule.onNodeWithText("已加入 · 已包含").assertIsDisplayed()
        composeRule.onNodeWithText("已选 2/4").assertIsDisplayed()
    }

    @Test
    fun completeIsDisabledUntilDraftHasCandidate() {
        var completed = false
        var picked = ""
        composeRule.setContent {
            var candidates by remember { mutableStateOf(emptyList<StationCandidate>()) }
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
                    onSuggestionToggle = {},
                    onStationToggle = {
                        picked = it
                        candidates = candidates + stationCandidate(it)
                    },
                    onToggleCity = {},
                    onRemoveCandidate = { name ->
                        candidates = candidates.filterNot { it.name == name }
                    },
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
        var candidates by mutableStateOf(listOf(stationCandidate("北京南")))
        composeRule.setContent {
            MaterialTheme {
                StationPickerScreen(
                    picker = StationPickerUi(
                        target = StationTarget.From,
                        initialCandidates = listOf(stationCandidate("北京南")),
                        draftCandidates = candidates,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = {},
                    onToggleCity = {},
                    onRemoveCandidate = { name ->
                        candidates = candidates.filterNot { it.name == name }
                    },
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
                        initialCandidates = listOf(stationCandidate("北京南")),
                        draftCandidates = listOf(
                            stationCandidate("北京南"),
                            stationCandidate("北京北"),
                        ),
                        discardPrompt = discardPrompt,
                    ),
                    onBack = {},
                    onQueryChanged = {},
                    onSuggestionToggle = {},
                    onStationToggle = {},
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

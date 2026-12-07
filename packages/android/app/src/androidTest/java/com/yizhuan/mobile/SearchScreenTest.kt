package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.state.ActionMessage
import com.yizhuan.mobile.state.AppUiState
import com.yizhuan.mobile.state.RecentQuery
import com.yizhuan.mobile.state.SearchParameters
import com.yizhuan.mobile.state.StationCandidate
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.state.StatusTone
import com.yizhuan.mobile.state.stationCandidate
import com.yizhuan.mobile.ui.SearchScreen
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SearchScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun screen(
        state: AppUiState,
        dataReady: Boolean = true,
        onAdd: (StationTarget) -> Unit = {},
        onRemove: (StationTarget, String) -> Unit = { _, _ -> },
        onSwap: () -> Unit = {},
        onRecent: (RecentQuery) -> Unit = {},
    ) {
        composeRule.setContent {
            MaterialTheme {
                SearchScreen(
                    state = state.copy(
                        dataStatus = state.dataStatus.copy(ready = dataReady),
                    ),
                    onImportZip = {},
                    onImport = {},
                    onSourceInputChanged = {},
                    onPaste = {},
                    onConnect = {},
                    onOpenStationPicker = onAdd,
                    onRemoveCandidate = onRemove,
                    onSwapStations = onSwap,
                    onDateChanged = {},
                    onOpenSearchOptions = {},
                    onRecentQueryClick = onRecent,
                    onSearch = {},
                    onRelaxTransfer = {},
                )
            }
        }
    }

    @Test
    fun showsCandidatesAndRemovesOne() {
        var removed: Pair<StationTarget, String>? = null
        screen(
            state = AppUiState(
                originCandidates = listOf(
                    stationCandidate("北京南"),
                    stationCandidate("北京朝阳"),
                ),
                destinationCandidates = listOf(stationCandidate("上海虹桥")),
            ),
            onRemove = { target, name -> removed = target to name },
        )

        composeRule.onNodeWithText("北京南").assertIsDisplayed()
        composeRule.onNodeWithText("北京朝阳").assertIsDisplayed()
        composeRule.onNodeWithText("2/4 个候选 · 还可添加 2 个").assertIsDisplayed()
        composeRule.onNodeWithText("首选").assertDoesNotExist()
        composeRule.onNodeWithContentDescription("移除候选北京朝阳").performClick()
        assertEquals(StationTarget.From to "北京朝阳", removed)
    }

    @Test
    fun keepsManagementAvailableAndExplainsLimitAtFourCandidates() {
        var added = false
        screen(
            state = AppUiState(
                originCandidates = listOf(
                    stationCandidate("北京南"),
                    stationCandidate("北京北"),
                    stationCandidate("北京朝阳"),
                    stationCandidate("北京丰台"),
                ),
            ),
            onAdd = { added = true },
        )

        composeRule.onNodeWithText("管理").assertIsEnabled()
        composeRule.onNodeWithText("4/4 个候选 · 已达上限").assertIsDisplayed()
        composeRule.onNodeWithText("管理").assertIsEnabled().performClick()
        assertTrue(added)
    }

    @Test
    fun swapsWholeCandidateLists() {
        var swapped = false
        screen(
            state = AppUiState(
                originCandidates = listOf(stationCandidate("北京南")),
                destinationCandidates = listOf(stationCandidate("上海虹桥")),
            ),
            onSwap = { swapped = true },
        )

        composeRule.onNodeWithText("交换出发与到达").performClick()
        assertTrue(swapped)
    }

    @Test
    fun recentQueryRestoresCandidates() {
        var applied: RecentQuery? = null
        val recent = RecentQuery(
            originCandidates = listOf(
                stationCandidate("北京南"),
                stationCandidate("北京朝阳"),
            ),
            destinationCandidates = listOf(stationCandidate("上海虹桥")),
            date = "2026-12-06",
        )
        screen(
            state = AppUiState(recentQueries = listOf(recent)),
            onRecent = { applied = it },
        )

        composeRule.onNodeWithText(recent.label).performScrollTo().performClick()
        assertEquals(recent, applied)
    }

    @Test
    fun cityChipShowsStationCountAndCoveredStationNote() {
        screen(
            state = AppUiState(
                originCandidates = listOf(
                    stationCandidate("北京南"),
                    StationCandidate(
                        name = "北京",
                        kind = "city",
                        stationCount = 3,
                        stations = listOf("北京南", "北京北", "北京朝阳"),
                    ),
                ),
            ),
        )

        composeRule.onNodeWithText("北京 · 3 站").assertIsDisplayed()
        composeRule.onNodeWithText("已含于北京").assertIsDisplayed()
        composeRule.onNodeWithText("2/4 个候选 · 还可添加 2 个").assertIsDisplayed()
    }

    @Test
    fun opensDatePicker() {
        screen(state = AppUiState(date = "2026-12-06"))

        composeRule.onNodeWithText("修改").performClick()
        composeRule.onNodeWithText("确定").assertIsDisplayed()
        composeRule.onNodeWithText("取消").performClick()
    }

    @Test
    fun statusMessageUsesPoliteLiveRegion() {
        screen(
            state = AppUiState(
                searchMessage = ActionMessage("正在查询…", StatusTone.Neutral),
            ),
        )

        composeRule.onNodeWithText("正在查询…").assert(
            SemanticsMatcher.expectValue(
                SemanticsProperties.LiveRegion,
                LiveRegionMode.Polite,
            ),
        )
    }

    @Test
    fun errorMessageUsesAssertiveLiveRegion() {
        screen(
            state = AppUiState(
                searchMessage = ActionMessage("查询失败", StatusTone.Error),
            ),
        )

        composeRule.onNodeWithText("查询失败").assert(
            SemanticsMatcher.expectValue(
                SemanticsProperties.LiveRegion,
                LiveRegionMode.Assertive,
            ),
        )
    }

    @Test
    fun dateCardExposesButtonRole() {
        screen(state = AppUiState())

        composeRule.onNodeWithTag("travel-date-card").assert(
            SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button),
        )
    }

    @Test
    fun functionalCardsHaveDistinctIdentitiesAndShowCustomizedParameters() {
        screen(
            state = AppUiState(
                searchParameters = SearchParameters(maxTransfers = 2),
            ),
        )

        composeRule.onNodeWithTag("origin-card").assertExists()
        composeRule.onNodeWithTag("destination-card").assertExists()
        composeRule.onNodeWithTag("travel-date-card").assertExists()
        composeRule.onNodeWithTag("search-parameters-card").assertExists()
        composeRule.onNodeWithText("已调整").assertIsDisplayed()
    }
}

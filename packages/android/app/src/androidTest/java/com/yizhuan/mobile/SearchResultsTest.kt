package com.yizhuan.mobile

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.FontScale
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.then
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.SearchParseResult
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.onlineLegKey
import com.yizhuan.mobile.state.CANDIDATE_KIND_CITY
import com.yizhuan.mobile.state.LegOnlineUi
import com.yizhuan.mobile.state.OnlineStatus
import com.yizhuan.mobile.state.StationCandidate
import com.yizhuan.mobile.ui.search.JourneyCard
import com.yizhuan.mobile.ui.search.SearchResults
import com.yizhuan.mobile.ui.search.toggleCollapsedKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SearchResultsTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun cardShowsActualStationsAndTightTransfer() {
        val view = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "杭州东"), arrive("杭州东")), tight = true),
        ).views.single()

        composeRule.setContent {
            MaterialTheme {
                JourneyCard(view)
            }
        }

        composeRule.onNodeWithText("北京南").assertIsDisplayed()
        composeRule.onNodeWithText("杭州东").assertIsDisplayed()
        composeRule.onNodeWithText("方案 1").assertIsDisplayed()
        composeRule.onNodeWithText("G1").assertIsDisplayed()
        composeRule.onNodeWithText("紧接续").assertIsDisplayed()
        composeRule.onNodeWithText("到达 杭州东").assertDoesNotExist()
        composeRule.onNodeWithText("换乘间隔只有 10 分钟", substring = true)
            .assertIsDisplayed()
    }

    @Test
    fun cardShowsOnlineAvailabilityAndRefetches() {
        val view = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "杭州东"), arrive("杭州东"))),
        ).views.single()
        val key = onlineLegKey("G1", "2026-12-06", "北京南", "杭州东")
        val result = OnlineEnhancementDto.parse(
            """
            {
              "train": "G1",
              "date": "2026-12-06",
              "fetchedAt": "2026-12-07 10:30:00",
              "availability": {"status": "ok", "items": [{"seat": "二等座", "count": "12", "price": 553}]},
              "punctuality": {"status": "ok", "delayMinutes": 0},
              "warnings": []
            }
            """.trimIndent(),
        )
        var refreshes = 0

        composeRule.setContent {
            MaterialTheme {
                JourneyCard(
                    view = view,
                    onlineByLeg = mapOf(key to LegOnlineUi(OnlineStatus.Loaded, result)),
                    onQueryOnline = { refreshes += 1 },
                )
            }
        }

        composeRule.onNodeWithText("12306 余票").assertIsDisplayed()
        composeRule.onNodeWithText("有票").assertIsDisplayed()
        composeRule.onNodeWithText("二等座").assertIsDisplayed()
        composeRule.onNodeWithText("12 张").assertIsDisplayed()
        composeRule.onNodeWithText("¥553").assertIsDisplayed()
        composeRule.onNodeWithText("正点").assertIsDisplayed()
        composeRule.onNodeWithText("12306 · 更新于 12-07 10:30").assertIsDisplayed()
        composeRule.onNodeWithText("刷新").performClick()
        assertEquals(1, refreshes)
    }

    @Test
    fun onlineResultCollapsesToSummaryAndRefreshesWithoutReopening() {
        val view = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "杭州东"), arrive("杭州东"))),
        ).views.single()
        val key = onlineLegKey("G1", "2026-12-06", "北京南", "杭州东")
        val result = OnlineEnhancementDto.parse(
            """
            {
              "train": "G1",
              "date": "2026-12-06",
              "fetchedAt": "2026-12-07 10:30:00",
              "availability": {"status": "ok", "items": [{"seat": "二等座", "count": "12", "price": 553}]},
              "punctuality": {"status": "ok", "delayMinutes": 0},
              "warnings": []
            }
            """.trimIndent(),
        )
        var refreshes = 0

        composeRule.setContent {
            MaterialTheme {
                var collapsed by remember { mutableStateOf(emptySet<String>()) }
                JourneyCard(
                    view = view,
                    onlineByLeg = mapOf(key to LegOnlineUi(OnlineStatus.Loaded, result)),
                    collapsedOnline = collapsed,
                    onToggleOnlineCollapsed = { onlineKey ->
                        collapsed = toggleCollapsedKey(collapsed, onlineKey)
                    },
                    onQueryOnline = { refreshes += 1 },
                )
            }
        }

        composeRule.onNodeWithText("二等座").assertIsDisplayed()
        composeRule.onNodeWithText("点按收起余票详情").performClick()
        composeRule.onNodeWithText("二等座").assertDoesNotExist()
        composeRule.onNodeWithText("12306 余票").assertIsDisplayed()
        composeRule.onNodeWithText("有票").assertIsDisplayed()
        composeRule.onNodeWithText("刷新").performClick()
        assertEquals(1, refreshes)
        composeRule.onNodeWithText("二等座").assertDoesNotExist()

        composeRule.onNodeWithText("点按展开席别与正晚点").performClick()
        composeRule.onNodeWithText("二等座").assertIsDisplayed()
        composeRule.onNodeWithText("12 张").assertIsDisplayed()
    }

    @Test
    fun collapsingOneOnlineLegKeepsOtherLegsExpanded() {
        val outcome = parseOutcome(
            view(
                lines = listOf(
                    leg("G1", "北京南", "南京南"),
                    wait(30),
                    leg("G2", "南京南", "上海虹桥"),
                    arrive("上海虹桥"),
                ),
            ),
        )
        val firstKey = onlineLegKey("G1", "2026-12-06", "北京南", "南京南")
        val secondKey = onlineLegKey("G2", "2026-12-06", "南京南", "上海虹桥")
        val online = mapOf(
            firstKey to LegOnlineUi(OnlineStatus.Loaded, onlineResult("G1", "二等座")),
            secondKey to LegOnlineUi(OnlineStatus.Loaded, onlineResult("G2", "一等座")),
        )

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "上海",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineByLeg = online,
                    )
                }
            }
        }

        composeRule.onAllNodesWithText("点按收起余票详情")[0].performClick()
        composeRule.onNodeWithText("二等座").assertDoesNotExist()
        composeRule.onNodeWithText("一等座").performScrollTo().assertIsDisplayed()
        assertEquals(
            1,
            composeRule.onAllNodesWithText("点按展开席别与正晚点")
                .fetchSemanticsNodes()
                .size,
        )
        assertEquals(
            1,
            composeRule.onAllNodesWithText("点按收起余票详情")
                .fetchSemanticsNodes()
                .size,
        )
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun collapsedOnlineStateSurvivesSavedStateRestore() {
        val outcome = parseOutcome(
            view(
                lines = listOf(
                    leg("G1", "北京南", "南京南"),
                    wait(30),
                    leg("G2", "南京南", "上海虹桥"),
                    arrive("上海虹桥"),
                ),
            ),
        )
        val firstKey = onlineLegKey("G1", "2026-12-06", "北京南", "南京南")
        val secondKey = onlineLegKey("G2", "2026-12-06", "南京南", "上海虹桥")
        val online = mapOf(
            firstKey to LegOnlineUi(OnlineStatus.Loaded, onlineResult("G1", "二等座")),
            secondKey to LegOnlineUi(OnlineStatus.Loaded, onlineResult("G2", "一等座")),
        )
        val restoration = StateRestorationTester(composeRule)

        restoration.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "上海",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineByLeg = online,
                    )
                }
            }
        }

        composeRule.onAllNodesWithText("点按收起余票详情")[0].performClick()
        composeRule.onNodeWithText("二等座").assertDoesNotExist()

        restoration.emulateSavedInstanceStateRestore()

        composeRule.onNodeWithText("二等座").assertDoesNotExist()
        composeRule.onNodeWithText("一等座").performScrollTo().assertIsDisplayed()
        assertEquals(
            1,
            composeRule.onAllNodesWithText("点按展开席别与正晚点")
                .fetchSemanticsNodes()
                .size,
        )
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun onlineResultStaysReadableAtTwoHundredPercentFont() {
        val view = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "杭州东"), arrive("杭州东"))),
        ).views.single()
        val key = onlineLegKey("G1", "2026-12-06", "北京南", "杭州东")
        val result = OnlineEnhancementDto.parse(
            """
            {
              "train": "G1",
              "date": "2026-12-06",
              "fetchedAt": "2026-12-07 10:30:00",
              "availability": {
                "status": "ok",
                "items": [
                  {"seat": "二等座", "count": "12", "price": 553, "discount": 7.6},
                  {"seat": "一等座", "count": "无", "price": 933}
                ]
              },
              "punctuality": {"status": "ok", "delayMinutes": 0},
              "warnings": []
            }
            """.trimIndent(),
        )

        composeRule.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.FontScale(2f) then
                    DeviceConfigurationOverride.ForcedSize(DpSize(360.dp, 640.dp)),
            ) {
                MaterialTheme {
                    Column(Modifier.verticalScroll(rememberScrollState())) {
                        JourneyCard(
                            view = view,
                            onlineByLeg = mapOf(
                                key to LegOnlineUi(OnlineStatus.Loaded, result),
                            ),
                            onQueryOnline = {},
                        )
                    }
                }
            }
        }

        composeRule.onNodeWithText("12306 余票").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("二等座").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("12 张").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("¥553 · 7.6折").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("刷新").performScrollTo().assertIsDisplayed()
    }

    @Test
    fun cardOnlyQueriesOnlineAfterExplicitTap() {
        val view = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "杭州东"), arrive("杭州东"))),
        ).views.single()
        var queries = 0

        composeRule.setContent {
            MaterialTheme {
                JourneyCard(view = view, onQueryOnline = { queries += 1 })
            }
        }

        assertEquals(0, queries)
        composeRule.onNodeWithText("查余票").performClick()
        assertEquals(1, queries)
    }

    @Test
    fun directCardKeepsPlatformTextOnOneLine() {
        val view = parseOutcome(
            view(
                lines = listOf(
                    leg("G9", "北京南", "上海虹桥", fromPlatform = "13", toPlatform = "3"),
                    arrive("上海虹桥"),
                ),
            ),
        ).views.single()

        composeRule.setContent {
            MaterialTheme {
                JourneyCard(view)
            }
        }

        composeRule.onNodeWithText("高铁直达").assertIsDisplayed()
        composeRule.onNodeWithText("高铁 1 段").assertDoesNotExist()
        composeRule.onNodeWithText("上 13 站台 · 下 3 站台").assertIsDisplayed()
        composeRule.onNodeWithText("直达运行").assertDoesNotExist()
    }

    @Test
    fun collapsedTransferCardKeepsTheLastLegVisible() {
        val view = parseOutcome(
            view(
                lines = listOf(
                    leg("C2573", "北京南", "滨海"),
                    city("滨海", "滨海港"),
                    wait(20),
                    leg("G999", "滨海港", "南京南"),
                    wait(25),
                    leg("G123", "南京南", "上海虹桥"),
                    arrive("上海虹桥"),
                ),
            ),
        ).views.single()

        composeRule.setContent {
            MaterialTheme {
                JourneyCard(view)
            }
        }

        composeRule.onNodeWithText("C2573").assertExists()
        composeRule.onNodeWithText("G123").assertExists()
        composeRule.onNodeWithText("G999").assertDoesNotExist()
        composeRule.onNodeWithText("中间行程已省略").assertIsDisplayed()
        composeRule.onNodeWithText("展开全部 7 段").assertExists()

        val first = composeRule.onNodeWithText("C2573").getUnclippedBoundsInRoot()
        val connector = composeRule.onNodeWithText("展开全部 7 段").getUnclippedBoundsInRoot()
        val last = composeRule.onNodeWithText("G123").getUnclippedBoundsInRoot()
        assertTrue(first.bottom < connector.top)
        assertTrue(connector.bottom < last.top)

        composeRule.onNodeWithText("展开全部 7 段").performClick()
        composeRule.onNodeWithText("G999").assertExists()
        composeRule.onNodeWithText("中间行程已省略").assertDoesNotExist()
        composeRule.onNodeWithText("收起行程").assertExists()
    }

    @Test
    fun filtersByActualStationWithoutReorderingAndKeepsEmptyStateDistinct() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "杭州东"), arrive("杭州东"))),
        )

        composeRule.setContent {
            MaterialTheme {
                SearchResults(
                    outcome = outcome,
                    queryFrom = "北京",
                    queryTo = "杭州",
                    canRelaxTransfer = true,
                    onEditDate = {},
                    onEditStations = {},
                    onRelaxTransfer = {},
                )
            }
        }

        assertEquals(
            1,
            composeRule.onAllNodesWithText("G1").fetchSemanticsNodes().size,
        )
        assertEquals(
            1,
            composeRule.onAllNodesWithText("G2").fetchSemanticsNodes().size,
        )
        composeRule.onNodeWithText("北京南 (1)").performClick()
        composeRule.onNodeWithText("杭州东 (1)").performClick()

        composeRule.onNodeWithText("当前筛选下无方案").assertIsDisplayed()
        composeRule.onNodeWithText("本次查询无方案").assertDoesNotExist()

        composeRule.onNodeWithText("清除筛选").performClick()
        assertEquals(
            1,
            composeRule.onAllNodesWithText("G1").fetchSemanticsNodes().size,
        )
        assertEquals(
            1,
            composeRule.onAllNodesWithText("G2").fetchSemanticsNodes().size,
        )
    }

    @Test
    fun onlyAvailableFilterNeverStartsNetworkRequests() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "南京南"), arrive("南京南"))),
            view(lines = listOf(leg("G3", "北京西", "杭州东"), arrive("杭州东"))),
        )
        val online = mapOf(
            onlineLegKey("G1", "2026-12-06", "北京南", "上海虹桥") to
                LegOnlineUi(
                    OnlineStatus.Loaded,
                    onlineResult("G1", "二等座"),
                ),
            onlineLegKey("G3", "2026-12-06", "北京西", "杭州东") to
                LegOnlineUi(
                    OnlineStatus.Loaded,
                    onlineResult("G3", "二等座", count = "无"),
                ),
        )
        var queries = 0
        var verifications = 0

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "杭州",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineByLeg = online,
                        onQueryOnline = { queries += 1 },
                        onlineConsentEnabled = true,
                        onVerifyOnline = { verifications += 1 },
                    )
                }
            }
        }

        composeRule.onNodeWithText("G1").assertExists()
        composeRule.onNodeWithText("G2").assertExists()
        composeRule.onNodeWithText("G3").assertExists()

        composeRule.onNodeWithText("只看有票").performScrollTo().performClick()

        composeRule.onNodeWithText("显示 1 / 3 个全程有票方案")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText("G1").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G2").assertDoesNotExist()
        composeRule.onNodeWithText("G3").assertDoesNotExist()
        assertEquals(0, queries)
        assertEquals(0, verifications)
    }

    @Test
    fun verificationIsExplicitAndUsesPreAvailabilityResults() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "南京南"), arrive("南京南"))),
        )
        var verifications = 0
        var verifiedTrains: List<String> = emptyList()

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "南京",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineConsentEnabled = true,
                        onVerifyOnline = { legs ->
                            verifications += 1
                            verifiedTrains = legs.map { it.trainCode }
                        },
                    )
                }
            }
        }

        composeRule.onNodeWithText("只看有票").performScrollTo().performClick()
        assertEquals(0, verifications)
        composeRule.onNodeWithText("还有 2 个方案待核验")
            .performScrollTo()
            .assertIsDisplayed()

        composeRule.onAllNodesWithText("核验当前结果")[0].performClick()

        assertEquals(1, verifications)
        assertEquals(listOf("G1", "G2"), verifiedTrains)
    }

    @Test
    fun availabilityEmptyStatesExplainPendingAndVerifiedOutcomes() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "南京南"), arrive("南京南"))),
        )
        var settingsOpened = 0

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "南京",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineConsentEnabled = false,
                        onOpenSettings = { settingsOpened += 1 },
                    )
                }
            }
        }

        composeRule.onNodeWithText("只看有票").performScrollTo().performClick()
        composeRule.onNodeWithText("还有 2 个方案待核验")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onAllNodesWithText("去设置")[0].performScrollTo().performClick()
        assertEquals(1, settingsOpened)
    }

    @Test
    fun verifiedButUnavailableEmptyStateReportsCounts() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "南京南"), arrive("南京南"))),
        )
        val online = mapOf(
            onlineLegKey("G1", "2026-12-06", "北京南", "上海虹桥") to
                LegOnlineUi(
                    OnlineStatus.Loaded,
                    onlineResult("G1", "二等座", count = "无"),
                ),
            onlineLegKey("G2", "2026-12-06", "天津南", "南京南") to
                LegOnlineUi(
                    OnlineStatus.Loaded,
                    onlineResult("G2", "二等座", count = "0"),
                ),
        )

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "南京",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineByLeg = online,
                        onlineConsentEnabled = true,
                    )
                }
            }
        }

        composeRule.onNodeWithText("只看有票").performScrollTo().performClick()
        composeRule.onNodeWithText("已核验的 2 个方案没有全程有票")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText(
            "其中售罄 2 个、部分有票 0 个、查询失败 0 个。",
        ).assertIsDisplayed()
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun onlyAvailableSurvivesRestoreAndResetsForNewSearch() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "天津南", "南京南"), arrive("南京南"))),
        )
        val online = mapOf(
            onlineLegKey("G1", "2026-12-06", "北京南", "上海虹桥") to
                LegOnlineUi(OnlineStatus.Loaded, onlineResult("G1", "二等座")),
        )
        val restoration = StateRestorationTester(composeRule)
        val generation = mutableStateOf(1)

        restoration.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "南京",
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                        onlineByLeg = online,
                        searchGeneration = generation.value,
                        onlineConsentEnabled = true,
                    )
                }
            }
        }

        composeRule.onNodeWithText("只看有票").performScrollTo().performClick()
        composeRule.onNodeWithText("G2").assertDoesNotExist()

        restoration.emulateSavedInstanceStateRestore()
        composeRule.onNodeWithText("G2").assertDoesNotExist()

        composeRule.runOnIdle { generation.value = 2 }
        composeRule.onNodeWithText("G2").performScrollTo().assertIsDisplayed()
    }

    @Test
    fun emptyResultShowsHubSuggestions() {
        val outcome = parseOutcome()

        composeRule.setContent {
            MaterialTheme {
                SearchResults(
                    outcome = outcome,
                    queryFrom = "北京",
                    queryTo = "杭州",
                    originCandidates = listOf(
                        StationCandidate("北京"),
                        StationCandidate("天津"),
                    ),
                    destinationCandidates = listOf(
                        StationCandidate("杭州"),
                        StationCandidate("上海"),
                    ),
                    canRelaxTransfer = true,
                    onEditDate = {},
                    onEditStations = {},
                    onRelaxTransfer = {},
                )
            }
        }

        composeRule.onNodeWithText("本次查询无方案").assertIsDisplayed()
        composeRule.onNodeWithText("已搜索 2 个出发候选、2 个到达候选。")
            .assertIsDisplayed()
        composeRule.onNodeWithText("可以中转的城市").assertIsDisplayed()
        composeRule.onNodeWithText("武汉").assertIsDisplayed()
        composeRule.onNodeWithText("更换日期").assertIsDisplayed()
        composeRule.onNodeWithText("增加候选").assertIsDisplayed()
    }

    @Test
    fun candidateFiltersCombineWithActualStationsAndKeepZeroCandidatesVisible() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "北京西", "杭州东"), arrive("杭州东"))),
            view(lines = listOf(leg("G3", "天津南", "上海南"), arrive("上海南"))),
        )
        val beijing = StationCandidate(
            name = "北京",
            kind = CANDIDATE_KIND_CITY,
            stationCount = 2,
            stations = listOf("北京南", "北京西"),
        )
        val shanghai = StationCandidate(
            name = "上海",
            kind = CANDIDATE_KIND_CITY,
            stationCount = 2,
            stations = listOf("上海虹桥", "上海南"),
        )

        composeRule.setContent {
            MaterialTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    SearchResults(
                        outcome = outcome,
                        queryFrom = "北京",
                        queryTo = "上海",
                        originCandidates = listOf(
                            beijing,
                            StationCandidate("天津南"),
                        ),
                        destinationCandidates = listOf(
                            shanghai,
                            StationCandidate("杭州东"),
                            StationCandidate("南京南"),
                        ),
                        canRelaxTransfer = true,
                        onEditDate = {},
                        onEditStations = {},
                        onRelaxTransfer = {},
                    )
                }
            }
        }

        composeRule.onNodeWithText(
            "查询：北京（2 站）、天津南 → 上海（2 站）、杭州东 等 3 个",
        ).assertIsDisplayed()
        composeRule.onNodeWithText("南京南 · 0 个")
            .performScrollTo()
            .assertIsDisplayed()

        composeRule.onNodeWithText("北京（2 站） · 2 个").performClick()
        composeRule.onNodeWithText("筛选后显示 2 / 共 3 个方案")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText("G1").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G2").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G3").assertDoesNotExist()

        composeRule.onNodeWithText("上海虹桥 (1)").performScrollTo().performClick()
        composeRule.onNodeWithText("筛选后显示 1 / 共 3 个方案")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText("G1").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G2").assertDoesNotExist()

        composeRule.onNodeWithText("南京南 · 0 个")
            .performScrollTo()
            .performClick()
        composeRule.onNodeWithText("筛选后显示 0 / 共 3 个方案")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText("当前筛选下无方案").assertIsDisplayed()

        composeRule.onNodeWithText("清除筛选").performClick()
        assertEquals(
            0,
            composeRule.onAllNodesWithText("筛选后显示", substring = true)
                .fetchSemanticsNodes()
                .size,
        )
        composeRule.onNodeWithText("G1").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G2").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G3").performScrollTo().assertIsDisplayed()
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun filtersAndCardsStayReachableAtTwoHundredPercentFontOnSmallScreen() {
        val outcome = parseOutcome(
            view(lines = listOf(leg("G1", "北京南", "上海虹桥"), arrive("上海虹桥"))),
            view(lines = listOf(leg("G2", "北京西", "杭州东"), arrive("杭州东"))),
        )
        val beijing = StationCandidate(
            name = "北京",
            kind = CANDIDATE_KIND_CITY,
            stationCount = 2,
            stations = listOf("北京南", "北京西"),
        )

        composeRule.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.FontScale(2f) then
                    DeviceConfigurationOverride.ForcedSize(DpSize(320.dp, 480.dp)),
            ) {
                MaterialTheme {
                    Column(Modifier.verticalScroll(rememberScrollState())) {
                        SearchResults(
                            outcome = outcome,
                            queryFrom = "北京",
                            queryTo = "上海",
                            originCandidates = listOf(
                                beijing,
                                StationCandidate("天津"),
                            ),
                            destinationCandidates = listOf(
                                StationCandidate("上海虹桥"),
                                StationCandidate("杭州东"),
                            ),
                            canRelaxTransfer = true,
                            onEditDate = {},
                            onEditStations = {},
                            onRelaxTransfer = {},
                        )
                    }
                }
            }
        }

        composeRule.onNodeWithText("到达候选").performScrollTo()
        composeRule.onNodeWithText("北京（2 站） · 2 个")
            .performScrollTo()
            .performClick()
        composeRule.onNodeWithText("北京（2 站） · 2 个").assertIsSelected()
        composeRule.onNodeWithText("筛选后显示 2 / 共 2 个方案")
            .performScrollTo()
            .assertIsDisplayed()
        composeRule.onNodeWithText("G1").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("G2").performScrollTo().assertIsDisplayed()
    }

    private fun parseOutcome(vararg views: String): SearchOutcomeDto {
        val result = SearchOutcomeDto.parse(outcome(*views))
        check(result is SearchParseResult.Success)
        return result.outcome
    }

    private fun outcome(vararg views: String): String = """
        {
          "journeys": [],
          "views": [${views.joinToString(",")}],
          "stats": "2 个方案",
          "text": "没有找到可行方案。",
          "networkNotice": "",
          "modeTitle": "高铁优先",
          "truncated": false,
          "hubs": [
            {
              "stationId": 7,
              "station": "武汉",
              "prevMinutes": 120,
              "prevTrains": 3,
              "nextMinutes": 150,
              "nextTrains": 4,
              "totalMinutes": 270
            }
          ],
          "dataAsOf": "2026-12-06",
          "travelDate": "2026-12-06",
          "staleNotice": ""
        }
    """.trimIndent()

    private fun view(
        lines: List<String>,
        tight: Boolean = false,
    ): String {
        val tightJson = if (tight) {
            """{"gapMinutes":10,"minTransferMinutes":15,"savedMinutes":5}"""
        } else {
            "null"
        }
        return """
            {
              "index": 1,
              "signature": "T1@2026-12-06:1>2;",
              "header": {
                "text": "2小时 · 换乘0次 · 高铁1段",
                "durationMinutes": 120,
                "durationText": "2小时",
                "spanDays": 0,
                "transferCount": 0,
                "highSpeedLegs": 1,
                "cityLegCount": 0,
                "rideMinutes": 120,
                "rideText": "2小时"
              },
              "lines": [${lines.joinToString(",")}],
              "firstDep": 480,
              "arrival": 600,
              "departText": "08:00",
              "arriveText": "10:00",
              "durationMinutes": 120,
              "transferCount": 0,
              "highSpeedLegs": 1,
              "tight": $tightJson
            }
        """.trimIndent()
    }

    private fun leg(
        trainCode: String,
        from: String,
        to: String,
        fromPlatform: String = "",
        toPlatform: String = "",
    ): String = """
        {
          "kind": "leg",
          "trainCode": "$trainCode",
          "serviceDate": "2026-12-06",
          "fromStation": "$from",
          "toStation": "$to",
          "departMinutes": 480,
          "arriveMinutes": 600,
          "departText": "08:00",
          "arriveText": "10:00",
          "durationMinutes": 120,
          "durationText": "2小时",
          "fromPlatform": "$fromPlatform",
          "toPlatform": "$toPlatform"
        }
    """.trimIndent()

    private fun arrive(station: String): String =
        """{"kind":"arrive","station":"$station","arriveMinutes":600,"arriveText":"10:00"}"""

    private fun onlineResult(
        train: String,
        seat: String,
        count: String = "12",
    ): OnlineEnhancementDto {
        return OnlineEnhancementDto.parse(
            """
            {
              "train": "$train",
              "date": "2026-12-06",
              "fetchedAt": "2026-12-07 10:30:00",
              "availability": {"status": "ok", "items": [{"seat": "$seat", "count": "$count", "price": 553}]},
              "punctuality": {"status": "ok", "delayMinutes": 0},
              "warnings": []
            }
            """.trimIndent(),
        )
    }

    private fun wait(minutes: Int): String =
        """{"kind":"wait","minutes":$minutes}"""

    private fun city(from: String, to: String): String = """
        {
          "kind": "city",
          "fromStation": "$from",
          "toStation": "$to",
          "startMinutes": 600,
          "endMinutes": 635,
          "startText": "10:00",
          "endText": "10:35",
          "minutes": 35,
          "source": "test"
        }
    """.trimIndent()
}

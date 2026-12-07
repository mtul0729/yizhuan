package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.yizhuan.mobile.state.AppUiState
import com.yizhuan.mobile.state.DataStatusUi
import com.yizhuan.mobile.ui.SettingsScreen
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ComposeSmokeTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun rendersComposeContent() {
        composeRule.setContent {
            MaterialTheme {
                Text("Compose smoke")
            }
        }

        composeRule.onNodeWithText("Compose smoke").assertIsDisplayed()
    }

    @Test
    fun settingsShowsInstallMetadata() {
        composeRule.setContent {
            MaterialTheme {
                SettingsScreen(
                    state = AppUiState(
                        dataStatus = DataStatusUi(
                            ready = true,
                            serviceDate = "2026-12-06",
                            dataVersion = "v9",
                            bundleId = "bundle-1",
                            fileCount = 7,
                            importedAt = "2026-12-06 10:00:00",
                            lastCheckedAt = "2026-12-06 11:00:00",
                        ),
                    ),
                    onImportZip = {},
                    onImport = {},
                    onSourceInputChanged = {},
                    onPaste = {},
                    onConnect = {},
                    onClearSource = {},
                    onUpdateSource = {},
                    onOnlineConsentChanged = {},
                    onDone = {},
                )
            }
        }

        listOf(
            "服务日：2026-12-06",
            "数据版本：v9",
            "数据包：bundle-1",
            "文件数：7 个",
            "导入时间：2026-12-06 10:00:00",
            "上次检查：2026-12-06 11:00:00",
        ).forEach { line ->
            composeRule.onNodeWithText(line, substring = true)
                .performScrollTo()
                .assertIsDisplayed()
        }
    }
}

package com.yizhuan.mobile

import android.net.Uri
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.yizhuan.mobile.state.AppScreen
import com.yizhuan.mobile.state.AppViewModel
import org.junit.Assert.assertEquals
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

@RunWith(AndroidJUnit4::class)
class MainActivityTest {
    @get:Rule
    val composeRule = createAndroidComposeRule<MainActivity>()

    companion object {
        @BeforeClass
        @JvmStatic
        fun resetAppData() {
            val context = InstrumentationRegistry.getInstrumentation().targetContext
            File(context.filesDir, "data").deleteRecursively()
        }
    }

    @Test
    fun showsGuideWhenDataIsMissing() {
        waitForGuide()

        composeRule.onNodeWithText("先准备数据").assertIsDisplayed()
        composeRule.onNodeWithText("查询").assertDoesNotExist()
    }

    @Test
    fun settingsOpenAndReturnToGuide() {
        waitForGuide()
        composeRule.onNodeWithText("设置").performClick()

        composeRule.onNodeWithText("数据状态").assertIsDisplayed()
        composeRule.onNodeWithText("返回").performClick()

        composeRule.onNodeWithText("先准备数据").assertIsDisplayed()
    }

    @Test
    fun guideConnectKeepsInputWhenAddressIsInvalid() {
        waitForGuide()
        composeRule.onNodeWithTag("sourceInput").performTextInput("not a url")
        composeRule.onNodeWithTag("connect").performScrollTo().performClick()

        composeRule.waitUntil(timeoutMillis = 10_000) {
            composeRule.onAllNodesWithText("地址校验失败", substring = true)
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
        composeRule.onNodeWithText("not a url").assertIsDisplayed()
    }

    @Test
    fun brokenZipReportsReadError() {
        waitForGuide()
        val file = File(composeRule.activity.cacheDir, "broken.zip")
        file.writeText("not a zip")
        val viewModel = ViewModelProvider(composeRule.activity)[AppViewModel::class.java]
        composeRule.runOnUiThread {
            viewModel.inspectPackageZip(Uri.fromFile(file))
        }

        composeRule.waitUntil(timeoutMillis = 10_000) {
            composeRule.onAllNodesWithText("读取数据包失败", substring = true)
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
        composeRule.onNodeWithText("先准备数据").assertIsDisplayed()
    }

    @Test
    fun viewModelStateSurvivesActivityRecreation() {
        waitForGuide()
        val viewModel = ViewModelProvider(composeRule.activity)[AppViewModel::class.java]
        composeRule.runOnUiThread {
            viewModel.onFromChanged("北京南")
            viewModel.openSettings()
        }

        composeRule.activityRule.scenario.recreate()
        composeRule.waitForIdle()

        val restored = ViewModelProvider(composeRule.activity)[AppViewModel::class.java]
        assertEquals("北京南", restored.uiState.value.from)
        assertEquals(AppScreen.Settings, restored.uiState.value.screen)
    }

    private fun waitForGuide() {
        composeRule.waitUntil(timeoutMillis = 10_000) {
            composeRule.onAllNodesWithText("先准备数据")
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
    }
}

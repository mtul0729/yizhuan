package com.yizhuan.mobile

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.test.ext.junit.runners.AndroidJUnit4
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
}

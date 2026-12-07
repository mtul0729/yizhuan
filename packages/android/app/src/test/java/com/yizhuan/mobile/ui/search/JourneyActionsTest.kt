package com.yizhuan.mobile.ui.search

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class JourneyActionsTest {
    @Test
    fun `copy reports success`() {
        val actions = JourneyActions(
            copyText = { true },
            shareText = { error("share must not run") },
        )

        assertEquals(JourneyActionFeedback.Copied, actions.copy("行程"))
        assertEquals("已复制行程", JourneyActionFeedback.Copied.message)
    }

    @Test
    fun `copy reports failure`() {
        val actions = JourneyActions(
            copyText = { false },
            shareText = { error("share must not run") },
        )

        assertEquals(JourneyActionFeedback.CopyFailed, actions.copy("行程"))
        assertEquals(
            "复制失败，无法写入剪贴板",
            JourneyActionFeedback.CopyFailed.message,
        )
    }

    @Test
    fun `copy failure covers thrown clipboard errors`() {
        val actions = JourneyActions(
            copyText = { error("clipboard unavailable") },
            shareText = { error("share must not run") },
        )

        assertEquals(JourneyActionFeedback.CopyFailed, actions.copy("行程"))
    }

    @Test
    fun `share reports success without a toast`() {
        val actions = JourneyActions(
            copyText = { error("copy must not run") },
            shareText = { true },
        )

        assertEquals(JourneyActionFeedback.Shared, actions.share("行程"))
        assertNull(JourneyActionFeedback.Shared.message)
    }

    @Test
    fun `share falls back to copy when no target exists`() {
        val actions = JourneyActions(
            copyText = { true },
            shareText = { false },
        )

        assertEquals(
            JourneyActionFeedback.ShareFallbackCopied,
            actions.share("行程"),
        )
        assertEquals(
            "没有可用的分享应用，已复制行程",
            JourneyActionFeedback.ShareFallbackCopied.message,
        )
    }

    @Test
    fun `share and copy both report failure`() {
        val actions = JourneyActions(
            copyText = { false },
            shareText = { error("no activity") },
        )

        assertEquals(
            JourneyActionFeedback.ShareAndCopyFailed,
            actions.share("行程"),
        )
        assertEquals(
            "分享失败，复制也未能完成",
            JourneyActionFeedback.ShareAndCopyFailed.message,
        )
    }
}

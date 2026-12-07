package com.yizhuan.mobile.ui.search

internal enum class JourneyActionFeedback(val message: String?) {
    Copied("已复制行程"),
    CopyFailed("复制失败，无法写入剪贴板"),
    Shared(null),
    ShareFallbackCopied("没有可用的分享应用，已复制行程"),
    ShareAndCopyFailed("分享失败，复制也未能完成"),
}

internal class JourneyActions(
    private val copyText: (String) -> Boolean,
    private val shareText: (String) -> Boolean,
) {
    fun copy(text: String): JourneyActionFeedback =
        if (attempt { copyText(text) }) {
            JourneyActionFeedback.Copied
        } else {
            JourneyActionFeedback.CopyFailed
        }

    fun share(text: String): JourneyActionFeedback = when {
        attempt { shareText(text) } -> JourneyActionFeedback.Shared
        attempt { copyText(text) } -> JourneyActionFeedback.ShareFallbackCopied
        else -> JourneyActionFeedback.ShareAndCopyFailed
    }

    private inline fun attempt(block: () -> Boolean): Boolean =
        runCatching(block).getOrDefault(false)
}

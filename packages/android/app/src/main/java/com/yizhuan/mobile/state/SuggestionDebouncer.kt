package com.yizhuan.mobile.state

const val STATION_SUGGEST_DEBOUNCE_MS = 200L

internal class SuggestionDebouncer(
    private val schedule: (Runnable, Long) -> Unit,
    private val cancel: (Runnable) -> Unit,
) {
    private var pending: Runnable? = null

    fun submit(delayMs: Long = STATION_SUGGEST_DEBOUNCE_MS, action: () -> Unit) {
        cancelPending()
        val runnable = object : Runnable {
            override fun run() {
                if (pending !== this) return
                pending = null
                action()
            }
        }
        pending = runnable
        schedule(runnable, delayMs)
    }

    fun cancelPending() {
        val runnable = pending ?: return
        pending = null
        cancel(runnable)
    }
}

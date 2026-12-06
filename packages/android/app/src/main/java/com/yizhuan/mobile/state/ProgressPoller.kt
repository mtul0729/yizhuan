package com.yizhuan.mobile.state

import android.os.Handler

internal class ProgressPoller(
    private val handler: Handler,
    private val readProgress: () -> String,
    private val isBusy: () -> Boolean,
    private val onProgress: (String) -> Unit,
) {
    private var runnable: Runnable? = null

    fun start() {
        stop()
        val baseline = runCatching(readProgress).getOrDefault("")
        val poller = object : Runnable {
            override fun run() {
                if (!isBusy()) {
                    runnable = null
                    return
                }
                val progress = runCatching(readProgress).getOrDefault("")
                if (progress.isNotBlank() && progress != baseline) {
                    onProgress(progress)
                }
                handler.postDelayed(this, 500)
            }
        }
        runnable = poller
        handler.postDelayed(poller, 400)
    }

    fun stop() {
        runnable?.let(handler::removeCallbacks)
        runnable = null
    }
}

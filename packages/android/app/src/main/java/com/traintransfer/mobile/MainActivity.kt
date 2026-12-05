package com.traintransfer.mobile

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.util.Log
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject
import uniffi.train_ffi.SearchInput
import uniffi.train_ffi.SearchMode
import uniffi.train_ffi.TrainFfi
import java.io.File
import java.util.concurrent.Executors

class MainActivity : Activity() {
    private val executor = Executors.newSingleThreadExecutor()
    private lateinit var output: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        output = TextView(this).apply {
            setPadding(32, 32, 32, 32)
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(Color.BLACK)
            setTextIsSelectable(true)
        }
        setContentView(ScrollView(this).apply { addView(output) })
        executor.execute { runSmoke() }
    }

    override fun onDestroy() {
        executor.shutdownNow()
        super.onDestroy()
    }

    private fun runSmoke() {
        val lines = mutableListOf("Android FFI 冒烟")
        try {
            val root = File(filesDir, "data")
            copyAssets("base", root)
            val dataDir = File(root, "base")
            lines += "数据目录：${dataDir.absolutePath}"

            val ffi = TrainFfi(dataDir.absolutePath)
            val search = ffi.search(
                SearchInput(
                    from = "北京南",
                    to = "上海虹桥",
                    optionsJson = """{"resultLimit":5,"minTransferMinutes":15}""",
                    travelDate = "",
                    mode = SearchMode.NORMAL,
                    slack = 0,
                    mobile = false,
                )
            )
            lines += "搜索：${summary(search)}"

            val window = ffi.snapshotWindow("2026-11-01", "2026-12-31")
            lines += "快照窗口：${summary(window)}"

            val nearest = ffi.nearestSnapshot("2026-12-01")
            lines += "最近快照：${summary(nearest)}"
        } catch (error: Exception) {
            lines += "失败：${error.message}"
            Log.e(TAG, "FFI smoke failed", error)
        }
        val text = lines.joinToString("\n\n")
        lines.forEach { Log.i(TAG, it) }
        runOnUiThread { output.text = text }
    }

    private fun summary(json: String): String {
        val body = JSONObject(json)
        val parts = mutableListOf<String>()
        body.optString("stats").takeIf { it.isNotEmpty() }?.let { parts += "stats=$it" }
        body.optString("modeTitle").takeIf { it.isNotEmpty() }?.let { parts += "mode=$it" }
        body.optJSONArray("journeys")?.let { parts += "journeys=${it.length()}" }
        body.optJSONArray("dates")?.let { parts += "dates=${it.length()}" }
        body.optJSONArray("records")?.let { parts += "records=${it.length()}" }
        body.optJSONObject("record")?.let { parts += "record=${it.optString("serviceDate")}" }
        if (body.has("date") && body.isNull("record")) {
            parts += "record=none"
        }
        return parts.joinToString("，").ifEmpty { json.take(200) }
    }

    private fun copyAssets(assetDir: String, targetRoot: File) {
        val children = assets.list(assetDir).orEmpty()
        if (children.isEmpty()) {
            val target = File(targetRoot, assetDir)
            target.parentFile?.mkdirs()
            assets.open(assetDir).use { input ->
                target.outputStream().use { output -> input.copyTo(output) }
            }
            return
        }
        children.forEach { child -> copyAssets("$assetDir/$child", targetRoot) }
    }

    companion object {
        private const val TAG = "TrainFfiSmoke"
    }
}

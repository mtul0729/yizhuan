package com.yizhuan.mobile

import android.app.Activity
import android.content.Intent
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.text.InputType
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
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
    private val appDataDir by lazy { File(filesDir, "data") }
    private val ffi by lazy { TrainFfi(appDataDir.absolutePath) }

    private lateinit var statusView: TextView
    private lateinit var importButton: Button
    private lateinit var fromInput: EditText
    private lateinit var toInput: EditText
    private lateinit var dateInput: EditText
    private lateinit var searchButton: Button
    private lateinit var resultView: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(24), dp(20), dp(24))
        }
        root.addView(title("yizhuan"))
        root.addView(
            TextView(this).apply {
                text = "离线铁路中转换乘查询"
                textSize = 14f
                setTextColor(0xFF666666.toInt())
                setPadding(0, dp(4), 0, dp(18))
            },
        )

        statusView = TextView(this).apply {
            textSize = 14f
            setPadding(0, 0, 0, dp(10))
        }
        root.addView(statusView)

        importButton = Button(this).apply {
            text = "导入数据包"
            setOnClickListener { pickDataPackage() }
        }
        root.addView(importButton, matchWidth())

        root.addView(label("出发站"))
        fromInput = input("例如：北京南")
        root.addView(fromInput, matchWidth())

        root.addView(label("目的站"))
        toInput = input("例如：上海虹桥")
        root.addView(toInput, matchWidth())

        root.addView(label("乘车日期（可留空）"))
        dateInput = input("YYYY-MM-DD").apply {
            inputType = InputType.TYPE_CLASS_DATETIME or InputType.TYPE_DATETIME_VARIATION_DATE
        }
        root.addView(dateInput, matchWidth())

        searchButton = Button(this).apply {
            text = "查询"
            setOnClickListener { runSearch() }
        }
        root.addView(searchButton, matchWidth())

        resultView = TextView(this).apply {
            text = "导入数据包后即可离线搜索。"
            textSize = 14f
            typeface = Typeface.MONOSPACE
            setTextIsSelectable(true)
            setPadding(0, dp(20), 0, 0)
        }
        root.addView(resultView, matchWidth())

        setContentView(
            ScrollView(this).apply {
                addView(root)
            },
        )
        refreshStatus()
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQUEST_IMPORT && resultCode == RESULT_OK) {
            data?.data?.let { importData(it) }
        }
    }

    override fun onDestroy() {
        executor.shutdownNow()
        super.onDestroy()
    }

    private fun pickDataPackage() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PREFIX_URI_PERMISSION,
            )
        }
        startActivityForResult(intent, REQUEST_IMPORT)
    }

    private fun importData(treeUri: Uri) {
        setBusy(true, "正在复制并导入数据包 ...")
        executor.execute {
            val staging = File(cacheDir, "import-${System.currentTimeMillis()}")
            try {
                staging.mkdirs()
                copyDocumentTree(treeUri, staging)
                val summary = JSONObject(ffi.importPackage(staging.absolutePath))
                val text = buildString {
                    append("数据导入完成。")
                    summary.optString("serviceDate").takeIf { it.isNotEmpty() }?.let {
                        append("\n服务日：").append(it)
                    }
                    summary.optString("dataVersion").takeIf { it.isNotEmpty() }?.let {
                        append("\n数据版本：").append(it)
                    }
                    if (summary.optInt("baseFiles") == 0) {
                        append("\n提示：该数据包不含静态参考数据，请改用带 base/ 的完整数据包。")
                    }
                }
                runOnUiThread {
                    refreshStatus()
                    resultView.text = text
                    setBusy(false)
                }
            } catch (error: Exception) {
                runOnUiThread {
                    resultView.text = "导入失败：${error.message ?: error.javaClass.simpleName}"
                    setBusy(false)
                }
            } finally {
                staging.deleteRecursively()
            }
        }
    }

    private fun runSearch() {
        val from = fromInput.text.toString().trim()
        val to = toInput.text.toString().trim()
        val date = dateInput.text.toString().trim()
        if (from.isEmpty() || to.isEmpty()) {
            resultView.text = "请填写出发站和目的站。"
            return
        }
        setBusy(true, "正在查询 ...")
        executor.execute {
            try {
                val body = JSONObject(
                    ffi.search(
                        SearchInput(
                            from = from,
                            to = to,
                            optionsJson = """{"resultLimit":20,"minTransferMinutes":15}""",
                            travelDate = date,
                            mode = SearchMode.NORMAL,
                            slack = 0,
                            mobile = true,
                        ),
                    ),
                )
                val text = body.optString("text").ifEmpty { "没有找到可行方案。" }
                val notices = listOf(
                    body.optString("networkNotice"),
                    body.optString("staleNotice"),
                ).filter { it.isNotBlank() }
                val output = if (notices.isEmpty()) {
                    text
                } else {
                    text + "\n\n" + notices.joinToString("\n")
                }
                runOnUiThread {
                    resultView.text = output
                    setBusy(false)
                }
            } catch (error: Exception) {
                runOnUiThread {
                    resultView.text = "查询失败：${error.message ?: error.javaClass.simpleName}"
                    setBusy(false)
                }
            }
        }
    }

    private fun refreshStatus() {
        try {
            val status = JSONObject(ffi.dataStatus())
            statusView.text = if (status.optBoolean("ready")) {
                buildString {
                    append("数据已就绪")
                    status.optString("serviceDate").takeIf { it.isNotEmpty() }?.let {
                        append(" · 服务日 ").append(it)
                    }
                    status.optString("dataVersion").takeIf { it.isNotEmpty() }?.let {
                        append(" · 版本 ").append(it)
                    }
                }
            } else {
                "尚未导入数据。请选择包含 state/ 和 base/ 的完整数据包目录。"
            }
            searchButton.isEnabled = status.optBoolean("ready")
        } catch (error: Exception) {
            statusView.text = "无法读取数据状态：${error.message}"
            searchButton.isEnabled = false
        }
    }

    private fun setBusy(busy: Boolean, message: String? = null) {
        importButton.isEnabled = !busy
        searchButton.isEnabled = !busy && statusView.text.startsWith("数据已就绪")
        message?.let { resultView.text = it }
    }

    private fun copyDocumentTree(treeUri: Uri, target: File) {
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        copyDocumentChildren(treeUri, rootId, target)
    }

    private fun copyDocumentChildren(treeUri: Uri, parentId: String, target: File) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val cursor = contentResolver.query(childrenUri, projection, null, null, null)
            ?: error("无法读取所选目录")
        cursor.use {
            while (it.moveToNext()) {
                val documentId = it.getString(0)
                val name = it.getString(1) ?: continue
                val mime = it.getString(2)
                val child = File(target, name)
                if (!child.canonicalPath.startsWith(target.canonicalPath + File.separator)) {
                    error("数据包包含不安全文件名：$name")
                }
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    child.mkdirs()
                    copyDocumentChildren(treeUri, documentId, child)
                } else {
                    val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId)
                    val input = contentResolver.openInputStream(uri)
                        ?: error("无法读取文件：$name")
                    input.use { source ->
                        child.outputStream().use { output -> source.copyTo(output) }
                    }
                }
            }
        }
    }

    private fun title(text: String) = TextView(this).apply {
        this.text = text
        textSize = 28f
        setTypeface(typeface, Typeface.BOLD)
    }

    private fun label(text: String) = TextView(this).apply {
        this.text = text
        textSize = 13f
        setPadding(0, dp(12), 0, dp(4))
    }

    private fun input(hintText: String) = EditText(this).apply {
        hint = hintText
        setSingleLine(true)
        textSize = 16f
    }

    private fun matchWidth() = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
    )

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    companion object {
        private const val REQUEST_IMPORT = 41
    }
}

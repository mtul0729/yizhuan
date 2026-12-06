package com.yizhuan.mobile.state

import android.app.Application
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import com.yizhuan.mobile.data.PackageDirectoryCopier
import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.SearchParseResult
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.data.parseStationSuggestions
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import uniffi.train_ffi.SearchInput
import uniffi.train_ffi.SearchMode
import uniffi.train_ffi.TrainFfi
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class AppViewModel(application: Application) : AndroidViewModel(application) {
    private val ffi by lazy {
        TrainFfi(File(application.filesDir, "data").absolutePath)
    }
    private val executor = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val suggestVersion = AtomicInteger(0)
    private val recentPrefs by lazy {
        getApplication<Application>().getSharedPreferences(
            "station-picker",
            Application.MODE_PRIVATE,
        )
    }
    private var progressPoller: Runnable? = null
    private val mutableUiState = MutableStateFlow(AppUiState())
    val uiState = mutableUiState.asStateFlow()

    init {
        executor.execute { loadStatuses() }
    }

    fun onFromChanged(value: String) {
        mutableUiState.update { it.copy(from = value) }
    }

    fun onToChanged(value: String) {
        mutableUiState.update { it.copy(to = value) }
    }

    fun onDateChanged(value: String) {
        mutableUiState.update { it.copy(date = value) }
    }

    fun openStationPicker(target: StationTarget) {
        if (mutableUiState.value.busy) return
        suggestVersion.incrementAndGet()
        mutableUiState.update {
            it.copy(
                stationPicker = StationPickerUi(
                    target = target,
                    recent = readRecentStations(),
                ),
            )
        }
    }

    fun closeStationPicker() {
        suggestVersion.incrementAndGet()
        mutableUiState.update { it.copy(stationPicker = StationPickerUi()) }
    }

    fun onStationQueryChanged(value: String) {
        val query = value.trim()
        val version = suggestVersion.incrementAndGet()
        mutableUiState.update {
            it.copy(
                stationPicker = it.stationPicker.copy(
                    query = query,
                    suggestions = emptyList(),
                    suggesting = query.isNotEmpty(),
                    expandedCities = emptySet(),
                    error = null,
                ),
            )
        }
        if (query.isEmpty()) return
        executor.execute {
            val result = runCatching { ffi.suggestStations(query, 8) }
            mainHandler.post {
                if (suggestVersion.get() != version) return@post
                val picker = mutableUiState.value.stationPicker
                if (picker.target == null || picker.query != query) return@post
                result.fold(
                    onSuccess = { raw ->
                        mutableUiState.update {
                            it.copy(
                                stationPicker = it.stationPicker.copy(
                                    suggestions = parseStationSuggestions(raw),
                                    suggesting = false,
                                ),
                            )
                        }
                    },
                    onFailure = { error ->
                        mutableUiState.update {
                            it.copy(
                                stationPicker = it.stationPicker.copy(
                                    suggestions = emptyList(),
                                    suggesting = false,
                                    error = errorText(error),
                                ),
                            )
                        }
                    },
                )
            }
        }
    }

    fun onStationSuggestionClick(suggestion: StationSuggestion) {
        if (suggestion.isCity) {
            toggleCity(suggestion.name)
        } else {
            selectStation(suggestion.name)
        }
    }

    fun toggleCity(name: String) {
        mutableUiState.update { state ->
            val expanded = state.stationPicker.expandedCities
            state.copy(
                stationPicker = state.stationPicker.copy(
                    expandedCities = if (name in expanded) {
                        expanded - name
                    } else {
                        expanded + name
                    },
                ),
            )
        }
    }

    fun selectStation(name: String) {
        val station = name.trim()
        if (station.isEmpty()) return
        val target = mutableUiState.value.stationPicker.target ?: return
        suggestVersion.incrementAndGet()
        val recent = rememberRecentStation(station)
        mutableUiState.update {
            it.copy(
                from = if (target == StationTarget.From) station else it.from,
                to = if (target == StationTarget.To) station else it.to,
                stationPicker = StationPickerUi(recent = recent),
                searchMessage = null,
            )
        }
    }

    fun onSourceUrlChanged(value: String) {
        mutableUiState.update { it.copy(sourceUrl = value) }
    }

    fun pasteSourceUrl(text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) {
            mutableUiState.update {
                it.copy(
                    sourceMessage = ActionMessage(
                        "剪贴板里没有可粘贴的文本。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        mutableUiState.update {
            it.copy(
                sourceUrl = trimmed,
                sourceMessage = ActionMessage(
                    "已粘贴地址，确认后点“保存地址”。",
                    StatusTone.Success,
                ),
            )
        }
    }

    fun openSettings() {
        mutableUiState.update { it.copy(screen = AppScreen.Settings) }
    }

    fun leaveSettings() {
        mutableUiState.update {
            it.copy(
                screen = if (it.dataStatus.ready) AppScreen.Search else AppScreen.Guide,
            )
        }
    }

    fun importDirectory(treeUri: Uri) {
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在复制并导入数据包…",
                importMessage = null,
            )
        }
        startProgressPolling()
        executor.execute {
            val application = getApplication<Application>()
            val staging = File(
                application.cacheDir,
                "import-${System.currentTimeMillis()}",
            )
            try {
                PackageDirectoryCopier.copyTree(
                    application.contentResolver,
                    treeUri,
                    staging,
                )
                val summary = JSONObject(ffi.importPackage(staging.absolutePath))
                val dataStatus = readDataStatus()
                val sourceStatus = readSourceStatus()
                val text = summaryText("数据导入完成。", summary).let {
                    if (summary.optInt("baseFiles") == 0) {
                        "$it\n提示：该数据包不含静态参考数据，请改用带 base/ 的完整数据包。"
                    } else {
                        it
                    }
                }
                mutableUiState.update {
                    it.copy(
                        dataStatus = dataStatus,
                        sourceStatus = sourceStatus,
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(text, StatusTone.Success),
                        screen = if (it.screen == AppScreen.Settings) {
                            AppScreen.Settings
                        } else if (dataStatus.ready) {
                            AppScreen.Search
                        } else {
                            AppScreen.Guide
                        },
                    )
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(),
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(
                            "导入失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            } finally {
                staging.deleteRecursively()
            }
        }
    }

    /** 读取 zip 清单，弹出替换确认；此时不改动本机数据。 */
    fun inspectPackageZip(uri: Uri) {
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在读取数据包…",
                importMessage = null,
                pendingZip = null,
            )
        }
        executor.execute {
            val application = getApplication<Application>()
            val target = File(
                application.cacheDir,
                "package-${System.currentTimeMillis()}.zip",
            )
            try {
                val input = application.contentResolver.openInputStream(uri)
                    ?: throw IllegalStateException("无法打开所选文件")
                input.use { source ->
                    target.outputStream().use { sink -> source.copyTo(sink) }
                }
                val info = JSONObject(ffi.inspectPackageZip(target.absolutePath))
                mutableUiState.update {
                    it.copy(
                        busy = false,
                        busyMessage = "",
                        pendingZip = PendingZip(
                            path = target.absolutePath,
                            fileName = displayName(application, uri),
                            serviceDate = info.optString("serviceDate"),
                            dataVersion = info.optString("dataVersion"),
                        ),
                    )
                }
            } catch (error: Exception) {
                target.delete()
                mutableUiState.update {
                    it.copy(
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(
                            "读取数据包失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            }
        }
    }

    fun confirmPendingZip() {
        val pending = mutableUiState.value.pendingZip ?: return
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在导入数据包…",
                pendingZip = null,
                importMessage = null,
            )
        }
        startProgressPolling()
        executor.execute {
            try {
                val summary = JSONObject(ffi.importPackageZip(pending.path))
                val dataStatus = readDataStatus()
                val text = summaryText("数据导入完成。", summary).let {
                    if (summary.optInt("baseFiles") == 0) {
                        "$it\n提示：该数据包不含静态参考数据，请改用带 base/ 的完整数据包。"
                    } else {
                        it
                    }
                }
                mutableUiState.update {
                    it.copy(
                        dataStatus = dataStatus,
                        sourceStatus = readSourceStatus(),
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(text, StatusTone.Success),
                        screen = if (it.screen == AppScreen.Settings) {
                            AppScreen.Settings
                        } else if (dataStatus.ready) {
                            AppScreen.Search
                        } else {
                            AppScreen.Guide
                        },
                    )
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(),
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(
                            "导入失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            } finally {
                File(pending.path).delete()
            }
        }
    }

    fun cancelPendingZip() {
        val pending = mutableUiState.value.pendingZip ?: return
        File(pending.path).delete()
        mutableUiState.update { it.copy(pendingZip = null) }
    }

    fun connectDataSource() {
        val state = mutableUiState.value
        if (state.busy) return
        val url = state.sourceUrl.trim()
        if (url.isEmpty()) {
            mutableUiState.update {
                it.copy(
                    sourceMessage = ActionMessage(
                        "请先粘贴或填写数据源地址。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在校验地址并导入数据…",
                sourceMessage = null,
            )
        }
        startProgressPolling()
        executor.execute {
            try {
                val summary = JSONObject(ffi.connectDataSource(url, true))
                val dataStatus = readDataStatus()
                mutableUiState.update {
                    it.copy(
                        dataStatus = dataStatus,
                        sourceStatus = readSourceStatus(),
                        sourceUrl = "",
                        busy = false,
                        busyMessage = "",
                        screen = if (dataStatus.ready) AppScreen.Search else it.screen,
                        sourceMessage = ActionMessage(
                            summaryText("已连接数据源并导入数据。", summary),
                            StatusTone.Success,
                        ),
                    )
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(),
                        sourceStatus = readSourceStatus(),
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            errorText(error),
                            StatusTone.Error,
                        ),
                    )
                }
            }
        }
    }

    fun clearDataSource() {
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在移除数据源设置…",
                sourceMessage = null,
            )
        }
        executor.execute {
            try {
                ffi.clearDataSource()
                mutableUiState.update {
                    it.copy(
                        sourceStatus = readSourceStatus(),
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            "已移除数据源设置；已导入的数据不会删除。",
                            StatusTone.Success,
                        ),
                    )
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            "移除数据源失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            }
        }
    }

    fun updateFromSource() {
        val state = mutableUiState.value
        if (state.busy) return
        if (!state.sourceStatus.configured) {
            mutableUiState.update {
                it.copy(
                    sourceMessage = ActionMessage(
                        "请先保存数据源地址。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在从数据源下载并导入…",
                sourceMessage = null,
            )
        }
        startProgressPolling()
        executor.execute {
            try {
                val summary = JSONObject(ffi.updateFromSource())
                val dataStatus = readDataStatus()
                mutableUiState.update {
                    it.copy(
                        dataStatus = dataStatus,
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            summaryText("数据更新完成。", summary),
                            StatusTone.Success,
                        ),
                    )
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(),
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            "下载或导入失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            }
        }
    }

    fun runSearch() {
        val state = mutableUiState.value
        if (state.busy) return
        val from = state.from.trim()
        val to = state.to.trim()
        if (from.isEmpty() || to.isEmpty()) {
            mutableUiState.update {
                it.copy(
                    searchMessage = ActionMessage(
                        "请填写出发站和目的站。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        if (!state.dataStatus.ready) {
            mutableUiState.update {
                it.copy(
                    searchMessage = ActionMessage(
                        "数据尚未就绪，请先导入或更新数据。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在查询…",
                searchMessage = null,
                resultText = "",
                searchOutcome = null,
                searchRawJson = "",
                searchDiagnostic = null,
            )
        }
        executor.execute {
            try {
                val rawJson = ffi.search(
                    SearchInput(
                        from = from,
                        to = to,
                        optionsJson = """{"resultLimit":20,"minTransferMinutes":${state.minTransferMinutes}}""",
                        travelDate = state.date.trim(),
                        mode = SearchMode.NORMAL,
                        slack = 0,
                        mobile = true,
                    ),
                )
                when (val parsed = SearchOutcomeDto.parse(rawJson)) {
                    is SearchParseResult.Success -> {
                        val outcome = parsed.outcome
                        val text = outcome.text.ifEmpty { "没有找到可行方案。" }
                        val notices = listOf(
                            outcome.networkNotice,
                            outcome.staleNotice,
                        ).filter { it.isNotBlank() }
                        val output = if (notices.isEmpty()) {
                            text
                        } else {
                            text + "\n\n" + notices.joinToString("\n")
                        }
                        mutableUiState.update {
                            it.copy(
                                resultText = output,
                                searchOutcome = outcome,
                                searchRawJson = parsed.rawJson,
                                searchDiagnostic = null,
                                lastQueryFrom = from,
                                lastQueryTo = to,
                                busy = false,
                                busyMessage = "",
                            )
                        }
                    }

                    is SearchParseResult.Failure -> {
                        val fallbackText = runCatching {
                            JSONObject(rawJson).optString("text")
                        }.getOrDefault("")
                        mutableUiState.update {
                            it.copy(
                                resultText = fallbackText.ifBlank {
                                    "查询结果解析失败，已保留原始响应供诊断。"
                                },
                                searchOutcome = null,
                                searchRawJson = parsed.rawJson,
                                searchDiagnostic = parsed.message,
                                busy = false,
                                busyMessage = "",
                            )
                        }
                    }
                }
            } catch (error: Exception) {
                mutableUiState.update {
                    it.copy(
                        busy = false,
                        busyMessage = "",
                        searchMessage = ActionMessage(
                            "查询失败：${errorText(error)}",
                            StatusTone.Error,
                        ),
                    )
                }
            }
        }
    }

    fun relaxTransfer() {
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(minTransferMinutes = (it.minTransferMinutes - 5).coerceAtLeast(5))
        }
        runSearch()
    }

    private fun loadStatuses() {
        val dataStatus = readDataStatus()
        val sourceStatus = readSourceStatus()
        mutableUiState.update {
            val screen = when (it.screen) {
                AppScreen.Loading -> if (dataStatus.ready) AppScreen.Search else AppScreen.Guide
                else -> it.screen
            }
            it.copy(
                dataStatus = dataStatus,
                sourceStatus = sourceStatus,
                screen = screen,
            )
        }
    }

    private fun readDataStatus(): DataStatusUi = try {
        val status = JSONObject(ffi.dataStatus())
        DataStatusUi(
            ready = status.optBoolean("ready"),
            serviceDate = status.optString("serviceDate"),
            dataVersion = status.optString("dataVersion"),
            bundleId = status.optString("bundleId"),
            fileCount = status.optInt("fileCount"),
            importedAt = status.optString("importedAt"),
            lastCheckedAt = status.optString("lastCheckedAt"),
        )
    } catch (error: Exception) {
        DataStatusUi(error = "无法读取数据状态：${errorText(error)}")
    }

    private fun readSourceStatus(): SourceStatusUi = try {
        val status = JSONObject(ffi.dataSourceStatus())
        SourceStatusUi(
            configured = status.optBoolean("configured"),
            summary = status.optString("summary"),
            url = status.optString("url"),
        )
    } catch (error: Exception) {
        SourceStatusUi(error = "无法读取数据源设置：${errorText(error)}")
    }

    private fun summaryText(prefix: String, summary: JSONObject): String = buildString {
        append(prefix)
        summary.optString("serviceDate").takeIf { it.isNotEmpty() }?.let {
            append("\n服务日：").append(it)
        }
        summary.optString("dataVersion").takeIf { it.isNotEmpty() }?.let {
            append("\n数据版本：").append(it)
        }
    }

    private fun displayName(application: Application, uri: Uri): String = try {
        application.contentResolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME),
            null,
            null,
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) cursor.getString(0) else null
        } ?: uri.lastPathSegment ?: "数据包.zip"
    } catch (_: Exception) {
        uri.lastPathSegment ?: "数据包.zip"
    }

    private fun readRecentStations(): List<String> =
        recentPrefs.getString(KEY_RECENT_STATIONS, "")
            .orEmpty()
            .split('\n')
            .map(String::trim)
            .filter(String::isNotEmpty)
            .distinct()
            .take(MAX_RECENT_STATIONS)

    private fun rememberRecentStation(station: String): List<String> {
        val recent = (listOf(station) + readRecentStations())
            .distinct()
            .take(MAX_RECENT_STATIONS)
        recentPrefs.edit()
            .putString(KEY_RECENT_STATIONS, recent.joinToString("\n"))
            .apply()
        return recent
    }

    private fun errorText(error: Throwable): String =
        error.message ?: error.javaClass.simpleName

    private fun startProgressPolling() {
        stopProgressPolling()
        val baseline = runCatching { ffi.lastProgress() }.getOrDefault("")
        val poller = object : Runnable {
            override fun run() {
                if (!mutableUiState.value.busy) {
                    progressPoller = null
                    return
                }
                val progress = runCatching { ffi.lastProgress() }.getOrDefault("")
                if (progress.isNotBlank() && progress != baseline) {
                    mutableUiState.update {
                        if (it.busy) it.copy(busyMessage = progress) else it
                    }
                }
                mainHandler.postDelayed(this, 500)
            }
        }
        progressPoller = poller
        mainHandler.postDelayed(poller, 400)
    }

    private fun stopProgressPolling() {
        progressPoller?.let(mainHandler::removeCallbacks)
        progressPoller = null
    }

    override fun onCleared() {
        stopProgressPolling()
        executor.shutdownNow()
        super.onCleared()
    }

    private companion object {
        const val KEY_RECENT_STATIONS = "recent-stations"
        const val MAX_RECENT_STATIONS = 6
    }
}

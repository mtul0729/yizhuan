package com.yizhuan.mobile.state

import android.app.Application
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.SavedStateHandle
import com.yizhuan.mobile.data.PackageDirectoryCopier
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.SearchParseResult
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.data.TrainRunStatus
import com.yizhuan.mobile.data.TrainRunStatusDto
import com.yizhuan.mobile.data.onlineKey
import com.yizhuan.mobile.data.onlineLegKey
import com.yizhuan.mobile.data.parseStationSuggestions
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import uniffi.train_ffi.SearchInput
import uniffi.train_ffi.SearchMode
import uniffi.train_ffi.TrainFfi
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

private const val ONLINE_VERIFY_BATCH_LIMIT = 16
private const val ONLINE_VERIFY_BUDGET_MS = 8_000L
private const val ONLINE_QUERY_TIMEOUT_MS = 12_000L

private fun SearchModeOption.toFfiMode(): SearchMode = when (this) {
    SearchModeOption.Normal -> SearchMode.NORMAL
    SearchModeOption.Multi -> SearchMode.MULTI
    SearchModeOption.Split -> SearchMode.SPLIT
}

class AppViewModel(
    application: Application,
    private val savedStateHandle: SavedStateHandle,
) : AndroidViewModel(application) {
    private val ffi by lazy {
        TrainFfi(File(application.filesDir, "data").absolutePath)
    }
    private val executor = Executors.newSingleThreadExecutor()
    private val onlineExecutor = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val suggestDebouncer = SuggestionDebouncer(
        schedule = { runnable, delay ->
            mainHandler.postDelayed(runnable, delay)
        },
        cancel = mainHandler::removeCallbacks,
    )
    private val suggestVersion = AtomicInteger(0)
    private val formStore by lazy {
        SearchFormStore(
            getApplication<Application>().getSharedPreferences(
            "station-picker",
            Application.MODE_PRIVATE,
            ),
        )
    }
    private val onboardingStore by lazy {
        getApplication<Application>().getSharedPreferences(
            "onboarding",
            Application.MODE_PRIVATE,
        )
    }
    private val formState = SearchFormSavedState(savedStateHandle)
    private val initialForm = formState.restore()
    private val mutableUiState = MutableStateFlow(
        AppUiState(
            showWelcome = !onboardingStore.getBoolean("welcome_seen", false),
            originCandidates = initialForm.originCandidates,
            destinationCandidates = initialForm.destinationCandidates,
            date = initialForm.date,
            searchParameters = formStore.searchParameters()
                ?: initialForm.searchParameters,
            recentQueries = formStore.recentQueries(),
        ),
    )
    private val progressPoller = ProgressPoller(
        handler = mainHandler,
        readProgress = { ffi.lastProgress() },
        isBusy = { mutableUiState.value.busy },
        onProgress = { message ->
            mutableUiState.update {
                if (it.busy) it.copy(busyMessage = message) else it
            }
        },
    )
    @Volatile
    private var onlineEpoch = 0
    @Volatile
    private var onlineVerificationEpoch = 0
    @Volatile
    private var onlineVerificationKeys: Set<String> = emptySet()
    val uiState = mutableUiState.asStateFlow()

    init {
        executor.execute { loadStatuses() }
    }

    fun dismissWelcome() {
        onboardingStore.edit().putBoolean("welcome_seen", true).apply()
        mutableUiState.update { it.copy(showWelcome = false) }
    }

    fun onFromChanged(value: String) {
        updateForm { it.copy(originCandidates = replacePrimary(it.originCandidates, value)) }
    }

    fun onToChanged(value: String) {
        updateForm {
            it.copy(destinationCandidates = replacePrimary(it.destinationCandidates, value))
        }
    }

    fun onDateChanged(value: String) {
        updateForm { it.copy(date = value) }
    }

    fun openStationPicker(target: StationTarget) {
        if (mutableUiState.value.busy) return
        suggestVersion.incrementAndGet()
        mutableUiState.update { state ->
            val candidates = when (target) {
                StationTarget.From -> state.originCandidates
                StationTarget.To -> state.destinationCandidates
            }
            state.copy(
                stationPicker = stationPickerFor(
                    target = target,
                    candidates = candidates,
                    recent = formStore.recentStations(),
                ),
            )
        }
    }

    fun requestCloseStationPicker() {
        val picker = mutableUiState.value.stationPicker
        if (picker.target == null) return
        if (picker.hasChanges) {
            mutableUiState.update {
                it.copy(
                    stationPicker = it.stationPicker.copy(discardPrompt = true),
                )
            }
        } else {
            closeStationPicker()
        }
    }

    fun cancelDiscardStationPicker() {
        mutableUiState.update {
            it.copy(stationPicker = it.stationPicker.copy(discardPrompt = false))
        }
    }

    fun confirmDiscardStationPicker() {
        closeStationPicker()
    }

    fun completeStationPicker() {
        val state = mutableUiState.value
        val picker = state.stationPicker
        val target = picker.target ?: return
        if (state.busy || picker.draftCandidates.isEmpty()) return
        suggestVersion.incrementAndGet()
        val changed = picker.hasChanges
        val next = when (target) {
            StationTarget.From -> state.copy(originCandidates = picker.draftCandidates)
            StationTarget.To ->
                state.copy(destinationCandidates = picker.draftCandidates)
        }.copy(
            stationPicker = StationPickerUi(),
            searchMessage = null,
            searchOutcome = if (changed) null else state.searchOutcome,
            resultText = if (changed) "" else state.resultText,
            searchRawJson = if (changed) "" else state.searchRawJson,
            searchDiagnostic = if (changed) null else state.searchDiagnostic,
        )
        mutableUiState.value = next
        persistForm(next)
    }

    private fun closeStationPicker() {
        suggestVersion.incrementAndGet()
        suggestDebouncer.cancelPending()
        mutableUiState.update { it.copy(stationPicker = StationPickerUi()) }
    }

    fun onStationQueryChanged(value: String) {
        val query = value.trim()
        val version = suggestVersion.incrementAndGet()
        suggestDebouncer.cancelPending()
        mutableUiState.update {
            it.copy(
                stationPicker = it.stationPicker.copy(
                    query = query,
                    suggestions = if (query.isEmpty()) {
                        emptyList()
                    } else {
                        it.stationPicker.suggestions
                    },
                    suggesting = query.isNotEmpty(),
                    expandedCities = emptySet(),
                    error = null,
                ),
            )
        }
        if (query.isEmpty()) return
        suggestDebouncer.submit {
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
                            Log.e("yizhuan", "station suggestions failed", error)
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
    }

    fun onStationSuggestionClick(suggestion: StationSuggestion) {
        if (suggestion.isCity) {
            toggleCityCandidate(suggestion)
        } else {
            toggleStationCandidate(suggestion.name)
        }
    }

    fun toggleCityExpanded(name: String) {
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

    fun toggleCityCandidate(suggestion: StationSuggestion) {
        val state = mutableUiState.value
        if (state.stationPicker.target == null) return
        val current = state.stationPicker.draftCandidates
        val adding = candidateByName(
            current,
            suggestion.name,
            CANDIDATE_KIND_CITY,
        ) == null
        val mutation = if (!adding) {
            CandidateMutation(dropCandidate(current, suggestion.name))
        } else {
            addCandidate(
                current,
                StationCandidate(
                    name = suggestion.name,
                    kind = CANDIDATE_KIND_CITY,
                    stationCount = suggestion.stationCount,
                    stations = suggestion.stations,
                ),
            )
        }
        applyCandidateMutation(mutation, adding = adding)
    }

    fun toggleStationCandidate(name: String) {
        val station = name.trim()
        if (station.isEmpty()) return
        val state = mutableUiState.value
        if (state.stationPicker.target == null) return
        val current = state.stationPicker.draftCandidates
        val explicit = candidateByName(current, station, CANDIDATE_KIND_STATION)
        val adding = explicit == null
        if (adding) {
            val covering = cityCovering(current, station)
            if (covering != null) {
                mutableUiState.update {
                    it.copy(
                        stationPicker = it.stationPicker.copy(
                            error = "“$station”已包含在城市“${covering.name}”中。",
                        ),
                    )
                }
                return
            }
        }
        val mutation = if (!adding) {
            CandidateMutation(dropCandidate(current, station))
        } else {
            addStationCandidate(current, station)
        }
        applyCandidateMutation(mutation, adding = adding, station = station)
    }

    private fun applyCandidateMutation(
        mutation: CandidateMutation,
        adding: Boolean,
        station: String? = null,
    ) {
        if (mutation.error != null) {
            mutableUiState.update {
                it.copy(stationPicker = it.stationPicker.copy(error = mutation.error))
            }
            return
        }
        suggestVersion.incrementAndGet()
        val recent = if (adding && station != null) {
            formStore.rememberStation(station)
        } else {
            null
        }
        mutableUiState.update {
            it.copy(
                stationPicker = it.stationPicker.copy(
                    draftCandidates = mutation.candidates,
                    error = null,
                    recent = recent ?: it.stationPicker.recent,
                ),
            )
        }
    }

    fun removeStationCandidate(name: String) {
        mutableUiState.update {
            it.copy(
                stationPicker = it.stationPicker.copy(
                    draftCandidates = dropCandidate(
                        it.stationPicker.draftCandidates,
                        name,
                    ),
                    error = null,
                ),
            )
        }
    }

    fun clearStationCandidates() {
        mutableUiState.update {
            it.copy(
                stationPicker = it.stationPicker.copy(
                    draftCandidates = emptyList(),
                    error = null,
                ),
            )
        }
    }

    fun removeCandidate(target: StationTarget, name: String) {
        updateForm { state ->
            when (target) {
                StationTarget.From ->
                    state.copy(originCandidates = dropCandidate(state.originCandidates, name))
                StationTarget.To ->
                    state.copy(
                        destinationCandidates = dropCandidate(
                            state.destinationCandidates,
                            name,
                        ),
                    )
            }.copy(searchMessage = null)
        }
    }

    fun swapStations() {
        updateForm { state ->
            val (origin, destination) =
                swapCandidates(state.originCandidates, state.destinationCandidates)
            state.copy(
                originCandidates = origin,
                destinationCandidates = destination,
                searchMessage = null,
            )
        }
    }

    fun applyRecentQuery(query: RecentQuery) {
        updateForm {
            it.copy(
                originCandidates = query.originCandidates,
                destinationCandidates = query.destinationCandidates,
                date = query.date,
                searchMessage = null,
            )
        }
    }

    fun onSourceInputChanged(value: String) {
        mutableUiState.update { it.copy(sourceInput = value) }
    }

    fun pasteSourceInput(text: String) {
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
        val pasted = if (isSourceJsonInput(trimmed)) {
            "已粘贴 source.json 内容，确认后点“连接并导入”。"
        } else {
            "已粘贴数据源地址，确认后点“连接并导入”。"
        }
        mutableUiState.update {
            it.copy(
                sourceInput = trimmed,
                sourceMessage = ActionMessage(
                    pasted,
                    StatusTone.Success,
                ),
            )
        }
    }

    fun openSettings() {
        mutableUiState.update { it.copy(screen = AppScreen.Settings) }
    }

    fun openSearchOptions() {
        mutableUiState.update { it.copy(screen = AppScreen.SearchOptions) }
    }

    fun leaveSettings() {
        mutableUiState.update {
            it.copy(screen = AppScreen.Search)
        }
    }

    fun setSearchParameters(parameters: SearchParameters) {
        if (mutableUiState.value.busy) return
        updateForm { it.copy(searchParameters = parameters) }
    }

    fun resetSearchParameters() {
        if (mutableUiState.value.busy) return
        updateForm { it.copy(searchParameters = SearchParameters()) }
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
        progressPoller.start()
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
                val dataStatus = readDataStatus(ffi)
                val sourceStatus = readSourceStatus(ffi)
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
                        } else {
                            AppScreen.Search
                        },
                    )
                }
            } catch (error: Exception) {
                Log.e("yizhuan", "import package failed", error)
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(ffi),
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
                Log.e("yizhuan", "inspect package failed", error)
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
        progressPoller.start()
        executor.execute {
            try {
                val summary = JSONObject(ffi.importPackageZip(pending.path))
                val dataStatus = readDataStatus(ffi)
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
                        sourceStatus = readSourceStatus(ffi),
                        busy = false,
                        busyMessage = "",
                        importMessage = ActionMessage(text, StatusTone.Success),
                        screen = if (it.screen == AppScreen.Settings) {
                            AppScreen.Settings
                        } else if (dataStatus.ready) {
                            AppScreen.Search
                        } else {
                            AppScreen.Search
                        },
                    )
                }
            } catch (error: Exception) {
                Log.e("yizhuan", "import package zip failed", error)
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(ffi),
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
        val input = state.sourceInput.trim()
        if (input.isEmpty()) {
            mutableUiState.update {
                it.copy(
                    sourceMessage = ActionMessage(
                        "请先粘贴 source.json 地址或内容。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        mutableUiState.update {
            it.copy(
                busy = true,
                busyMessage = "正在校验数据源…",
                sourceMessage = null,
            )
        }
        executor.execute {
            try {
                val isText = isSourceJsonInput(input)
                val preview = JSONObject(ffi.previewDataSource(input, isText))
                val hosts = preview.optJSONArray("hosts")
                val values = buildList {
                    if (hosts != null) {
                        for (index in 0 until hosts.length()) {
                            hosts.optString(index).takeIf(String::isNotBlank)?.let(::add)
                        }
                    }
                }
                mutableUiState.update {
                    it.copy(
                        busy = false,
                        busyMessage = "",
                        pendingSource = PendingSource(
                            input = input,
                            isText = isText,
                            hosts = values,
                            summary = preview.optString("summary"),
                        ),
                    )
                }
            } catch (error: Exception) {
                Log.e("yizhuan", "preview data source failed", error)
                mutableUiState.update {
                    it.copy(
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

    fun confirmPendingSource() {
        val pending = mutableUiState.value.pendingSource ?: return
        if (mutableUiState.value.busy) return
        mutableUiState.update {
            it.copy(
                pendingSource = null,
                busy = true,
                busyMessage = "正在保存数据源并导入数据…",
                sourceMessage = null,
            )
        }
        progressPoller.start()
        executor.execute {
            try {
                val raw = if (pending.isText) {
                    ffi.connectDataSourceText(pending.input, true)
                } else {
                    ffi.connectDataSource(pending.input, true)
                }
                val summary = JSONObject(raw)
                val dataStatus = readDataStatus(ffi)
                mutableUiState.update {
                    it.copy(
                        dataStatus = dataStatus,
                        sourceStatus = readSourceStatus(ffi),
                        sourceInput = "",
                        busy = false,
                        busyMessage = "",
                        screen = AppScreen.Search,
                        sourceMessage = ActionMessage(
                            summaryText("已连接数据源并导入数据。", summary),
                            StatusTone.Success,
                        ),
                    )
                }
            } catch (error: Exception) {
                Log.e("yizhuan", "connect data source failed", error)
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(ffi),
                        sourceStatus = readSourceStatus(ffi),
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

    fun cancelPendingSource() {
        mutableUiState.update { it.copy(pendingSource = null) }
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
                        sourceStatus = readSourceStatus(ffi),
                        busy = false,
                        busyMessage = "",
                        sourceMessage = ActionMessage(
                            "已移除数据源设置；已导入的数据不会删除。",
                            StatusTone.Success,
                        ),
                    )
                }
            } catch (error: Exception) {
                Log.e("yizhuan", "clear data source failed", error)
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
        progressPoller.start()
        executor.execute {
            try {
                val summary = JSONObject(ffi.updateFromSource())
                val dataStatus = readDataStatus(ffi)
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
                Log.e("yizhuan", "update from source failed", error)
                mutableUiState.update {
                    it.copy(
                        dataStatus = readDataStatus(ffi),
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
        onlineEpoch += 1
        onlineVerificationEpoch += 1
        onlineVerificationKeys = emptySet()
        val originCandidates = state.originCandidates
        val destinationCandidates = state.destinationCandidates
        val candidateError =
            validateCandidates(originCandidates, "出发站")
                ?: validateCandidates(destinationCandidates, "目的站")
        if (candidateError != null) {
            mutableUiState.update {
                it.copy(
                    searchMessage = ActionMessage(candidateError, StatusTone.Error),
                )
            }
            return
        }
        val from = originCandidates.first().name
        val to = destinationCandidates.first().name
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
        val parameterError = state.searchParameters.validationError()
        if (parameterError != null) {
            mutableUiState.update {
                it.copy(
                    searchMessage = ActionMessage(parameterError, StatusTone.Error),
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
                onlineByLeg = emptyMap(),
                onlineVerification = OnlineVerificationUi(),
                searchGeneration = it.searchGeneration + 1,
            )
        }
        val travelDate = state.date.trim().ifEmpty {
            SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
        }
        executor.execute {
            try {
                val rawJson = ffi.search(
                    SearchInput(
                        from = from,
                        to = to,
                        optionsJson = state.searchParameters.optionsJson(),
                        travelDate = travelDate,
                        mode = state.searchParameters.mode.toFfiMode(),
                        slack = 0,
                        mobile = true,
                        originCandidates = candidatesForRequest(originCandidates),
                        destinationCandidates = candidatesForRequest(destinationCandidates),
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
                        val recent = rememberRecentQuery(
                            formStore.recentQueries(),
                            RecentQuery(
                                originCandidates = originCandidates,
                                destinationCandidates = destinationCandidates,
                                date = state.date.trim(),
                            ),
                        )
                        formStore.saveRecentQueries(recent)
                        mutableUiState.update {
                            it.copy(
                                resultText = output,
                                searchOutcome = outcome,
                                searchRawJson = parsed.rawJson,
                                searchDiagnostic = null,
                                lastQueryFrom = from,
                                lastQueryTo = to,
                                lastQueryOriginCandidates = originCandidates,
                                lastQueryDestinationCandidates = destinationCandidates,
                                recentQueries = recent,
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
                Log.e("yizhuan", "search failed", error)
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
        updateForm {
            it.copy(
                searchParameters = it.searchParameters.copy(
                    minTransferMinutes = (
                        it.searchParameters.minTransferMinutes - 5
                        ).coerceAtLeast(5),
                ),
            )
        }
        runSearch()
    }

    fun queryOnline(leg: JourneyLegDto) {
        if (!mutableUiState.value.onlineConsent.enabled) {
            mutableUiState.update {
                it.copy(
                    searchMessage = ActionMessage(
                        "在线查询未开启，请先到设置页阅读提示并开启。",
                        StatusTone.Error,
                    ),
                )
            }
            return
        }
        val serviceDate = leg.onlineDate.ifBlank { leg.serviceDate }
        val key = onlineLegKey(
            trainCode = leg.trainCode,
            serviceDate = serviceDate,
            fromStation = leg.fromStation,
            toStation = leg.toStation,
        )
        if (leg.trainCode.isBlank() || serviceDate.isBlank()) {
            val failure = LegOnlineUi(
                status = OnlineStatus.Failed,
                error = "缺少车次或乘车日期",
            )
            mutableUiState.update {
                it.copy(onlineByLeg = it.onlineByLeg + (key to failure))
            }
            return
        }
        if (mutableUiState.value.onlineByLeg[key]?.status == OnlineStatus.Loading) return
        val epoch = onlineEpoch
        mutableUiState.update {
            it.copy(
                onlineByLeg = it.onlineByLeg + (key to LegOnlineUi(OnlineStatus.Loading)),
            )
        }
        onlineExecutor.execute {
            val next = loadLegOnline(leg, serviceDate, ONLINE_QUERY_TIMEOUT_MS)
            if (epoch != onlineEpoch) return@execute
            mutableUiState.update {
                it.copy(onlineByLeg = it.onlineByLeg + (key to next))
            }
        }
    }

    fun verifyOnline(legs: List<JourneyLegDto>) {
        if (!mutableUiState.value.onlineConsent.enabled) {
            mutableUiState.update {
                it.copy(
                    onlineVerification = it.onlineVerification.copy(
                        message = "在线查询未开启，请先到设置页阅读提示并开启。",
                    ),
                )
            }
            return
        }
        if (mutableUiState.value.onlineVerification.running) return
        val pending = legs
            .distinctBy(JourneyLegDto::onlineKey)
            .filter { needsOnlineVerification(mutableUiState.value.onlineByLeg[it.onlineKey()]) }
        if (pending.isEmpty()) {
            mutableUiState.update {
                it.copy(
                    onlineVerification = it.onlineVerification.copy(
                        message = "当前列表的区间都已核验。",
                    ),
                )
            }
            return
        }
        val selected = pending.take(ONLINE_VERIFY_BATCH_LIMIT)
        val overflow = pending.size - selected.size
        val epoch = ++onlineVerificationEpoch
        val searchEpoch = onlineEpoch
        val keys = selected.map(JourneyLegDto::onlineKey).toSet()
        onlineVerificationKeys = keys
        mutableUiState.update { current ->
            current.copy(
                onlineByLeg = current.onlineByLeg + selected.associate { leg ->
                    leg.onlineKey() to LegOnlineUi(OnlineStatus.Loading)
                },
                onlineVerification = OnlineVerificationUi(
                    running = true,
                    completed = 0,
                    total = selected.size,
                    message = if (overflow > 0) {
                        "本轮最多核验 $ONLINE_VERIFY_BATCH_LIMIT 个区间，" +
                            "剩余 $overflow 个下次继续。"
                    } else {
                        null
                    },
                ),
            )
        }
        onlineExecutor.execute {
            val deadline = System.nanoTime() + ONLINE_VERIFY_BUDGET_MS * 1_000_000
            var done = 0
            var failed = 0
            for (leg in selected) {
                if (epoch != onlineVerificationEpoch || searchEpoch != onlineEpoch) {
                    return@execute
                }
                val remainingMs = (deadline - System.nanoTime()) / 1_000_000
                if (remainingMs <= 0) break
                val key = leg.onlineKey()
                val next = loadLegOnline(
                    leg,
                    leg.onlineDate.ifBlank { leg.serviceDate },
                    remainingMs.coerceIn(1, ONLINE_QUERY_TIMEOUT_MS),
                )
                if (epoch != onlineVerificationEpoch || searchEpoch != onlineEpoch) {
                    return@execute
                }
                if (next.status == OnlineStatus.Failed) failed += 1
                done += 1
                mutableUiState.update {
                    it.copy(
                        onlineByLeg = it.onlineByLeg + (key to next),
                        onlineVerification = it.onlineVerification.copy(
                            running = true,
                            completed = done,
                        ),
                    )
                }
            }
            if (epoch != onlineVerificationEpoch || searchEpoch != onlineEpoch) {
                return@execute
            }
            val skipped = selected.size - done
            val notes = buildList {
                if (failed > 0) add("$failed 个区间查询失败。")
                if (skipped > 0) {
                    add("8 秒预算用完，$skipped 个区间仍未核验；可再次点击继续。")
                }
                if (overflow > 0) {
                    add(
                        "本轮最多核验 $ONLINE_VERIFY_BATCH_LIMIT 个区间，" +
                            "剩余 $overflow 个下次继续。",
                    )
                }
            }
            mutableUiState.update { current ->
                current.copy(
                    onlineByLeg = current.onlineByLeg.mapValues { (key, ui) ->
                        if (key in keys && ui.status == OnlineStatus.Loading) {
                            LegOnlineUi(OnlineStatus.Idle)
                        } else {
                            ui
                        }
                    },
                    onlineVerification = OnlineVerificationUi(
                        running = false,
                        completed = done,
                        total = selected.size,
                        message = notes.joinToString(" ").ifBlank {
                            "已核验 $done 个区间。"
                        },
                    ),
                )
            }
            onlineVerificationKeys = emptySet()
        }
    }

    fun cancelOnlineVerification() {
        onlineVerificationEpoch += 1
        val keys = onlineVerificationKeys
        onlineVerificationKeys = emptySet()
        mutableUiState.update { current ->
            current.copy(
                onlineByLeg = if (keys.isEmpty()) {
                    current.onlineByLeg
                } else {
                    current.onlineByLeg.mapValues { (key, ui) ->
                        if (key in keys && ui.status == OnlineStatus.Loading) {
                            LegOnlineUi(OnlineStatus.Idle)
                        } else {
                            ui
                        }
                    }
                },
                onlineVerification = current.onlineVerification.copy(
                    running = false,
                    message = "已取消核验；未完成的区间保持未核验。",
                ),
            )
        }
    }

    /**
     * 取一段余票；结果不是 `ok` 时再查 12306 开行日历。
     *
     * 只有开行状态能确认 `stopped` 时才允许方案被剔除，网络失败或未知状态
     * 只保留为查询失败，不能当成“未开行”。
     */
    private fun loadLegOnline(
        leg: JourneyLegDto,
        serviceDate: String,
        timeoutMs: Long,
    ): LegOnlineUi {
        val ticket = try {
            val raw = if (timeoutMs >= ONLINE_QUERY_TIMEOUT_MS) {
                ffi.queryOnline(
                    leg.trainCode,
                    serviceDate,
                    leg.fromStation,
                    leg.toStation,
                )
            } else {
                ffi.queryOnlineWithTimeout(
                    leg.trainCode,
                    serviceDate,
                    leg.fromStation,
                    leg.toStation,
                    timeoutMs.coerceIn(1, ONLINE_QUERY_TIMEOUT_MS).toInt().toUInt(),
                )
            }
            LegOnlineUi(
                status = OnlineStatus.Loaded,
                result = OnlineEnhancementDto.parse(raw),
            )
        } catch (error: Exception) {
            Log.e("yizhuan", "online query failed", error)
            LegOnlineUi(
                status = OnlineStatus.Failed,
                error = errorText(error),
            )
        }
        if (ticket.status == OnlineStatus.Loaded && ticket.result?.availability?.status == "ok") {
            return ticket
        }
        val runStatus = try {
            TrainRunStatusDto.parse(
                ffi.trainRunStatus(
                    leg.trainCode,
                    serviceDate,
                    timeoutMs.coerceIn(500, ONLINE_QUERY_TIMEOUT_MS).toInt().toUInt(),
                ),
            ).status
        } catch (error: Exception) {
            Log.e("yizhuan", "train run status query failed", error)
            TrainRunStatus.Unknown
        }
        return ticket.copy(runStatus = runStatus)
    }

    fun setOnlineConsent(enabled: Boolean) {
        if (mutableUiState.value.busy) return
        val wasEnabled = mutableUiState.value.onlineConsent.enabled
        executor.execute {
            val next = try {
                parseOnlineConsent(ffi.setOnlineConsent(enabled))
            } catch (error: Exception) {
                Log.e("yizhuan", "online consent update failed", error)
                mutableUiState.value.onlineConsent.copy(
                    error = "无法保存在线查询设置：${errorText(error)}",
                )
            }
            mutableUiState.update { it.copy(onlineConsent = next) }
            if (!wasEnabled && next.enabled && next.error == null) {
                val legs = mutableUiState.value.searchOutcome?.views
                    ?.flatMap(::journeyLegs)
                    ?.distinctBy(JourneyLegDto::onlineKey)
                    .orEmpty()
                if (legs.isNotEmpty()) verifyOnline(legs)
            }
        }
    }

    private fun loadStatuses() {
        val dataStatus = readDataStatus(ffi)
        val sourceStatus = readSourceStatus(ffi)
        val onlineConsent = readOnlineConsent(ffi)
        mutableUiState.update {
            val screen = when (it.screen) {
                AppScreen.Loading -> AppScreen.Search
                else -> it.screen
            }
            it.copy(
                dataStatus = dataStatus,
                sourceStatus = sourceStatus,
                onlineConsent = onlineConsent,
                screen = screen,
            )
        }
    }

    private fun persistForm(state: AppUiState) {
        formState.persist(state)
        formStore.saveSearchParameters(state.searchParameters)
    }

    private fun updateForm(transform: (AppUiState) -> AppUiState) {
        val next = transform(mutableUiState.value)
        mutableUiState.value = next
        persistForm(next)
    }

    private fun replacePrimary(
        candidates: List<StationCandidate>,
        value: String,
    ): List<StationCandidate> {
        val name = value.trim()
        if (name.isEmpty()) return emptyList()
        return listOf(stationCandidate(name)) +
            candidates.drop(1).filterNot { it.name == name }
    }

    override fun onCleared() {
        progressPoller.stop()
        executor.shutdownNow()
        onlineExecutor.shutdownNow()
        super.onCleared()
    }

}

internal fun isSourceJsonInput(value: String): Boolean {
    val normalized = value.trimStart().removePrefix("\uFEFF").trimStart()
    return normalized.startsWith("{")
}

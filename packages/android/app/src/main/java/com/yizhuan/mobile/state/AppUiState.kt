package com.yizhuan.mobile.state

import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.StationSuggestion

enum class AppScreen {
    Loading,
    Search,
    SearchOptions,
    Settings,
}

enum class StatusTone {
    Neutral,
    Success,
    Error,
}

data class ActionMessage(
    val text: String,
    val tone: StatusTone = StatusTone.Neutral,
)

data class DataStatusUi(
    val ready: Boolean = false,
    val serviceDate: String = "",
    val dataVersion: String = "",
    val bundleId: String = "",
    val fileCount: Int = 0,
    val importedAt: String = "",
    val lastCheckedAt: String = "",
    val error: String? = null,
)

data class SourceStatusUi(
    val configured: Boolean = false,
    val summary: String = "",
    val url: String = "",
    val error: String? = null,
)

data class OnlineConsentUi(
    val enabled: Boolean = false,
    val message: String = "在线查询默认关闭。",
    val error: String? = null,
)

data class PendingZip(
    val path: String,
    val fileName: String,
    val serviceDate: String,
    val dataVersion: String,
)

data class PendingSource(
    val input: String,
    val isText: Boolean,
    val hosts: List<String>,
    val summary: String,
)

enum class OnlineStatus {
    Idle,
    Loading,
    Loaded,
    Failed,
}

data class LegOnlineUi(
    val status: OnlineStatus = OnlineStatus.Idle,
    val result: OnlineEnhancementDto? = null,
    val error: String? = null,
    val runStatus: String = "",
)

data class OnlineVerificationUi(
    val running: Boolean = false,
    val completed: Int = 0,
    val total: Int = 0,
    val message: String? = null,
)

enum class StationTarget {
    From,
    To,
}

data class StationPickerUi(
    val target: StationTarget? = null,
    val initialCandidates: List<StationCandidate> = emptyList(),
    val draftCandidates: List<StationCandidate> = emptyList(),
    val query: String = "",
    val suggestions: List<StationSuggestion> = emptyList(),
    val suggesting: Boolean = false,
    val expandedCities: Set<String> = emptySet(),
    val recent: List<String> = emptyList(),
    val error: String? = null,
    val discardPrompt: Boolean = false,
) {
    val hasChanges: Boolean get() = draftCandidates != initialCandidates
}

fun stationCandidates(picker: StationPickerUi): List<StationCandidate> =
    picker.draftCandidates

fun stationPickerFor(
    target: StationTarget,
    candidates: List<StationCandidate>,
    recent: List<String>,
): StationPickerUi = StationPickerUi(
    target = target,
    initialCandidates = candidates,
    draftCandidates = candidates,
    recent = recent,
)

data class AppUiState(
    val screen: AppScreen = AppScreen.Loading,
    val showWelcome: Boolean = false,
    val dataStatus: DataStatusUi = DataStatusUi(),
    val sourceStatus: SourceStatusUi = SourceStatusUi(),
    val sourceInput: String = "",
    val originCandidates: List<StationCandidate> = emptyList(),
    val destinationCandidates: List<StationCandidate> = emptyList(),
    val date: String = "",
    val searchParameters: SearchParameters = SearchParameters(),
    val lastQueryFrom: String = "",
    val lastQueryTo: String = "",
    val lastQueryOriginCandidates: List<StationCandidate> = emptyList(),
    val lastQueryDestinationCandidates: List<StationCandidate> = emptyList(),
    val recentQueries: List<RecentQuery> = emptyList(),
    val resultText: String = "",
    val searchOutcome: SearchOutcomeDto? = null,
    val searchRawJson: String = "",
    val searchDiagnostic: String? = null,
    val busy: Boolean = false,
    val busyMessage: String = "",
    val importMessage: ActionMessage? = null,
    val sourceMessage: ActionMessage? = null,
    val searchMessage: ActionMessage? = null,
    val pendingZip: PendingZip? = null,
    val pendingSource: PendingSource? = null,
    val stationPicker: StationPickerUi = StationPickerUi(),
    val onlineByLeg: Map<String, LegOnlineUi> = emptyMap(),
    val onlineConsent: OnlineConsentUi = OnlineConsentUi(),
    val onlineVerification: OnlineVerificationUi = OnlineVerificationUi(),
    val searchGeneration: Int = 0,
) {
    val from: String get() = originCandidates.firstOrNull()?.name.orEmpty()
    val to: String get() = destinationCandidates.firstOrNull()?.name.orEmpty()
}

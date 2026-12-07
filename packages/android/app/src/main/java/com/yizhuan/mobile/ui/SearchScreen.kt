package com.yizhuan.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.state.AppUiState
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.state.MAX_CANDIDATE_NAMES
import com.yizhuan.mobile.state.RecentQuery
import com.yizhuan.mobile.state.SearchModeOption
import com.yizhuan.mobile.state.SearchParameters
import com.yizhuan.mobile.state.StationCandidate
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.state.candidateLabel
import com.yizhuan.mobile.state.candidateNote
import com.yizhuan.mobile.state.minutesToClock
import com.yizhuan.mobile.ui.search.SearchResults
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(
    state: AppUiState,
    onImportZip: () -> Unit,
    onImport: () -> Unit,
    onSourceInputChanged: (String) -> Unit,
    onPaste: () -> Unit,
    onConnect: () -> Unit,
    onOpenStationPicker: (StationTarget) -> Unit,
    onRemoveCandidate: (StationTarget, String) -> Unit,
    onSwapStations: () -> Unit,
    onDateChanged: (String) -> Unit,
    onOpenSearchOptions: () -> Unit,
    onRecentQueryClick: (RecentQuery) -> Unit,
    onSearch: () -> Unit,
    onRelaxTransfer: () -> Unit,
    onQueryOnline: (JourneyLegDto) -> Unit = {},
    onVerifyOnline: (List<JourneyLegDto>) -> Unit = {},
    onCancelOnlineVerification: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
) {
    var showDatePicker by remember { mutableStateOf(false) }
    val outcome = state.searchOutcome

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(8.dp)
                    .background(
                        color = if (state.dataStatus.ready) {
                            MaterialTheme.colorScheme.primary
                        } else {
                            MaterialTheme.colorScheme.error
                        },
                        shape = CircleShape,
                    ),
            )
            Text(
                text = dataSummary(state),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (!state.dataStatus.ready) {
            SourceSetupCard(
                state = state,
                onImportZip = onImportZip,
                onImport = onImport,
                onSourceInputChanged = onSourceInputChanged,
                onPaste = onPaste,
                onConnect = onConnect,
            )
        }
        CandidateSection(
            direction = StationDirection.Origin,
            label = "出发站",
            candidates = state.originCandidates,
            placeholder = "点击选择出发站，可添加多个候选",
            enabled = !state.busy,
            onAdd = { onOpenStationPicker(StationTarget.From) },
            onRemove = { onRemoveCandidate(StationTarget.From, it) },
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.Center,
        ) {
            FilledTonalButton(
                onClick = onSwapStations,
                enabled = !state.busy &&
                    (state.originCandidates.isNotEmpty() ||
                        state.destinationCandidates.isNotEmpty()),
                shape = RoundedCornerShape(50),
                contentPadding = PaddingValues(horizontal = 18.dp, vertical = 8.dp),
            ) {
                Text("⇅", modifier = Modifier.clearAndSetSemantics {})
                Spacer(Modifier.width(4.dp))
                Text("交换出发与到达")
            }
        }
        CandidateSection(
            direction = StationDirection.Destination,
            label = "目的站",
            candidates = state.destinationCandidates,
            placeholder = "点击选择目的站，可添加多个候选",
            enabled = !state.busy,
            onAdd = { onOpenStationPicker(StationTarget.To) },
            onRemove = { onRemoveCandidate(StationTarget.To, it) },
        )
        TravelDateField(
            date = state.date,
            enabled = !state.busy,
            onPick = { showDatePicker = true },
            onClear = { onDateChanged("") },
        )
        SearchParametersCard(
            parameters = state.searchParameters,
            enabled = !state.busy,
            onClick = onOpenSearchOptions,
        )
        RecentQueries(
            queries = state.recentQueries,
            enabled = !state.busy,
            onClick = onRecentQueryClick,
        )
        Button(
            onClick = onSearch,
            enabled = !state.busy &&
                state.dataStatus.ready &&
                state.originCandidates.isNotEmpty() &&
                state.destinationCandidates.isNotEmpty(),
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 56.dp),
            shape = RoundedCornerShape(18.dp),
        ) {
            Text("查询")
        }

        StatusMessage(state.importMessage, Modifier.fillMaxWidth())
        BusyMessage(state.busyMessage, Modifier.fillMaxWidth())
        StatusMessage(state.searchMessage, Modifier.fillMaxWidth())

        when {
            outcome != null -> SearchResults(
                outcome = outcome,
                queryFrom = state.lastQueryFrom.ifBlank { state.from },
                queryTo = state.lastQueryTo.ifBlank { state.to },
                originCandidates = state.lastQueryOriginCandidates,
                destinationCandidates = state.lastQueryDestinationCandidates,
                canRelaxTransfer = state.searchParameters.minTransferMinutes > 5,
                onEditDate = { showDatePicker = true },
                onEditStations = { onOpenStationPicker(StationTarget.From) },
                onRelaxTransfer = onRelaxTransfer,
                onlineByLeg = state.onlineByLeg,
                onQueryOnline = onQueryOnline,
                searchGeneration = state.searchGeneration,
                onlineVerification = state.onlineVerification,
                onlineConsentEnabled = state.onlineConsent.enabled,
                onVerifyOnline = onVerifyOnline,
                onCancelOnlineVerification = onCancelOnlineVerification,
                onOpenSettings = onOpenSettings,
            )

            state.resultText.isNotBlank() -> {
                Card(modifier = Modifier.fillMaxWidth()) {
                    SelectionContainer {
                        Text(
                            text = state.resultText,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.padding(18.dp),
                        )
                    }
                }
            }

            else -> Text(
                text = "查询结果会显示在这里。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    if (showDatePicker) {
        TravelDatePickerDialog(
            initialDate = state.date,
            onDismiss = { showDatePicker = false },
            onConfirm = {
                onDateChanged(it)
                showDatePicker = false
            },
        )
    }
}

@Composable
@OptIn(ExperimentalLayoutApi::class)
private fun CandidateSection(
    direction: StationDirection,
    label: String,
    candidates: List<StationCandidate>,
    placeholder: String,
    enabled: Boolean,
    onAdd: () -> Unit,
    onRemove: (String) -> Unit,
) {
    val tone = stationTone(direction)
    val glyph = when (direction) {
        StationDirection.Origin -> FeatureGlyph.Departure
        StationDirection.Destination -> FeatureGlyph.Arrival
    }
    val tag = when (direction) {
        StationDirection.Origin -> "origin-card"
        StationDirection.Destination -> "destination-card"
    }
    FeatureCard(
        tone = tone,
        modifier = Modifier.testTag(tag),
    ) {
        FeatureHeader(
            glyph = glyph,
            tone = tone,
            title = label,
            subtitle = candidateCountText(candidates.size),
            subtitleColor = if (candidates.size >= MAX_CANDIDATE_NAMES) {
                MaterialTheme.colorScheme.error
            } else {
                tone.content.copy(alpha = 0.72f)
            },
            trailing = {
                TextButton(
                    onClick = onAdd,
                    enabled = enabled,
                    colors = ButtonDefaults.textButtonColors(contentColor = tone.accent),
                ) {
                    Text(if (candidates.isEmpty()) "选择" else "管理")
                }
            },
        )
        if (candidates.isEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = placeholder,
                    style = MaterialTheme.typography.bodyMedium,
                    color = tone.content.copy(alpha = 0.78f),
                )
                OutlinedButton(
                    onClick = onAdd,
                    enabled = enabled,
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp),
                    shape = RoundedCornerShape(14.dp),
                    border = BorderStroke(1.dp, tone.accent.copy(alpha = 0.42f)),
                    colors = ButtonDefaults.outlinedButtonColors(
                        contentColor = tone.accent,
                    ),
                ) {
                    Text(if (direction == StationDirection.Origin) "选择出发站" else "选择目的站")
                }
            }
        } else {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                candidates.forEach { candidate ->
                    CandidateChip(
                        candidate = candidate,
                        candidates = candidates,
                        tone = tone,
                        enabled = enabled,
                        onRemove = { onRemove(candidate.name) },
                    )
                }
            }
        }
    }
}

@Composable
private fun CandidateChip(
    candidate: StationCandidate,
    candidates: List<StationCandidate>,
    tone: FeatureTone,
    enabled: Boolean,
    onRemove: () -> Unit,
) {
    val note = candidateNote(candidate, candidates)
    Surface(
        modifier = Modifier.widthIn(max = 280.dp),
        shape = RoundedCornerShape(12.dp),
        color = tone.accent.copy(alpha = 0.10f),
        contentColor = tone.content,
        border = BorderStroke(1.dp, tone.accent.copy(alpha = 0.20f)),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .padding(start = 12.dp),
                verticalArrangement = Arrangement.spacedBy(1.dp),
            ) {
                Text(
                    text = candidateLabel(candidate),
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (note != null) {
                    Text(
                        text = note,
                        style = MaterialTheme.typography.bodySmall,
                        color = tone.accent,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            IconButton(
                onClick = onRemove,
                enabled = enabled,
                modifier = Modifier.semantics {
                    contentDescription = "移除候选${candidate.name}"
                },
            ) {
                Text("×", style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

private fun candidateCountText(count: Int): String = when {
    count >= MAX_CANDIDATE_NAMES ->
        "$count/$MAX_CANDIDATE_NAMES 个候选 · 已达上限"
    count == 0 -> "0/$MAX_CANDIDATE_NAMES 个候选"
    else ->
        "$count/$MAX_CANDIDATE_NAMES 个候选 · 还可添加 ${MAX_CANDIDATE_NAMES - count} 个"
}

@Composable
private fun TravelDateField(
    date: String,
    enabled: Boolean,
    onPick: () -> Unit,
    onClear: () -> Unit,
) {
    val tone = dateTone()
    FeatureCard(
        tone = tone,
        modifier = Modifier
            .clickable(enabled = enabled, onClick = onPick)
            .semantics { role = Role.Button }
            .testTag("travel-date-card"),
    ) {
        FeatureHeader(
            glyph = FeatureGlyph.Date,
            tone = tone,
            title = "乘车日期",
            subtitle = if (date.isBlank()) {
                "未指定日期，查询时按今天"
            } else {
                "已指定日期"
            },
            trailing = {
                Column(horizontalAlignment = Alignment.End) {
                    Text(
                        text = if (date.isBlank()) "选择" else "修改",
                        style = MaterialTheme.typography.labelLarge,
                        color = tone.accent,
                        modifier = Modifier.padding(horizontal = 8.dp),
                    )
                    if (date.isNotBlank() && enabled) {
                        TextButton(
                            onClick = onClear,
                            contentPadding = PaddingValues(horizontal = 8.dp),
                        ) {
                            Text("清除")
                        }
                    }
                }
            },
        )
        Text(
            text = date.ifBlank { "今天" },
            style = MaterialTheme.typography.headlineSmall,
            color = tone.content,
        )
    }
}

@Composable
private fun SearchParametersCard(
    parameters: SearchParameters,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val tone = parametersTone()
    val customized = parameters != SearchParameters()
    FeatureCard(
        tone = tone,
        modifier = Modifier
            .clickable(enabled = enabled, onClick = onClick)
            .semantics { role = Role.Button }
            .testTag("search-parameters-card"),
    ) {
        FeatureHeader(
            glyph = FeatureGlyph.Parameters,
            tone = tone,
            title = "搜索参数",
            subtitle = if (customized) "已自定义本次查询" else "使用默认搜索设置",
            trailing = {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (customized) {
                        FeatureBadge(text = "已调整", tone = tone)
                    }
                    Text(
                        text = "调整",
                        style = MaterialTheme.typography.labelLarge,
                        color = tone.accent,
                        modifier = Modifier.padding(horizontal = 8.dp),
                    )
                }
            },
        )
        Text(
            text = searchParameterSummary(parameters),
            style = MaterialTheme.typography.bodyLarge,
            color = tone.content,
        )
        Text(
            text = searchParameterDetails(parameters),
            style = MaterialTheme.typography.bodySmall,
            color = tone.content.copy(alpha = 0.68f),
        )
    }
}

private fun searchParameterSummary(parameters: SearchParameters): String = buildString {
    append(searchModeLabel(parameters.mode))
    append(" · 最多 ").append(parameters.maxTransfers).append(" 次中转")
    append(" · 最短 ").append(parameters.minTransferMinutes).append(" 分钟")
    append(" · 前 ").append(parameters.resultLimit).append(" 条")
}

private fun searchParameterDetails(parameters: SearchParameters): String = buildString {
    append("出发 ")
    if (parameters.anyDepartureTime) {
        append("不限")
    } else {
        append(minutesToClock(parameters.earliestDeparture))
        append("–")
        append(minutesToClock(parameters.latestDeparture))
    }
    append(" · 到达 ")
    if (parameters.earliestArrival == 0 && parameters.latestArrival == 1439) {
        append("不限")
    } else {
        append(minutesToClock(parameters.earliestArrival))
        append("–")
        append(minutesToClock(parameters.latestArrival))
    }
    if (parameters.arrivalSameDay) append(" · 当天到达")
    if (parameters.arrivalNextDay) append(" · 次日到达")
    if (parameters.includeSameCityAtOrigin) append(" · 出发含同城")
    if (parameters.includeSameCityAtDestination) append(" · 到达含同城")
    if (parameters.restrictTransfersToStations) append(" · 指定换乘站")
    if (parameters.mustPassStations.isNotBlank()) append(" · 有必经站")
    if (parameters.bannedTrainNumbers.isNotBlank()) append(" · 排除车次")
    if (parameters.excludeNoHardSeat) append(" · 排除无硬座")
    if (parameters.excludeAllSoftSleeper) append(" · 排除全软卧")
    if (parameters.allowOvernightTransfer) append(" · 允许隔夜换乘")
    if (parameters.allowedTypes != "GDCSTKZNVY") {
        append(" · 车型 ")
        append(parameters.allowedTypes.toCharArray().joinToString("/"))
    }
}

private fun searchModeLabel(mode: SearchModeOption): String =
    when (mode) {
        SearchModeOption.Normal -> "普通"
        SearchModeOption.Multi -> "多换乘"
        SearchModeOption.Split -> "拆段"
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RecentQueries(
    queries: List<RecentQuery>,
    enabled: Boolean,
    onClick: (RecentQuery) -> Unit,
) {
    if (queries.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            text = "最近查询",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            queries.forEach { query ->
                AssistChip(
                    onClick = { onClick(query) },
                    enabled = enabled,
                    label = {
                        Text(
                            text = query.label,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TravelDatePickerDialog(
    initialDate: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
) {
    val pickerState = rememberDatePickerState(
        initialSelectedDateMillis = isoDateToMillis(initialDate),
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(
                onClick = {
                    pickerState.selectedDateMillis?.let { millis ->
                        onConfirm(millisToIsoDate(millis))
                    }
                },
                enabled = pickerState.selectedDateMillis != null,
            ) {
                Text("确定")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消")
            }
        },
    ) {
        DatePicker(state = pickerState)
    }
}

private fun isoDateToMillis(value: String): Long? {
    val text = value.trim()
    if (text.isEmpty()) return null
    return runCatching { isoDateFormat().parse(text)?.time }.getOrNull()
}

private fun millisToIsoDate(millis: Long): String = isoDateFormat().format(Date(millis))

private fun isoDateFormat(): SimpleDateFormat =
    SimpleDateFormat("yyyy-MM-dd", Locale.US).apply {
        isLenient = false
        timeZone = TimeZone.getTimeZone("UTC")
    }

private fun dataSummary(state: AppUiState): String = buildString {
    append(if (state.dataStatus.ready) "数据已就绪" else "数据尚未就绪")
    state.dataStatus.serviceDate.takeIf { it.isNotEmpty() }?.let {
        append(" · 服务日 ").append(it)
    }
    state.dataStatus.dataVersion.takeIf { it.isNotEmpty() }?.let {
        append(" · 版本 ").append(it)
    }
}

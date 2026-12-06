package com.yizhuan.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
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
    onOpenStationPicker: (StationTarget) -> Unit,
    onRemoveCandidate: (StationTarget, String) -> Unit,
    onSwapStations: () -> Unit,
    onDateChanged: (String) -> Unit,
    onOpenSearchOptions: () -> Unit,
    onRecentQueryClick: (RecentQuery) -> Unit,
    onSearch: () -> Unit,
    onRelaxTransfer: () -> Unit,
    onQueryOnline: (JourneyLegDto) -> Unit = {},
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
        Text(
            text = dataSummary(state),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        CandidateSection(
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
            TextButton(
                onClick = onSwapStations,
                enabled = !state.busy &&
                    (state.originCandidates.isNotEmpty() ||
                        state.destinationCandidates.isNotEmpty()),
            ) {
                Text("⇅", modifier = Modifier.clearAndSetSemantics {})
                Spacer(Modifier.width(4.dp))
                Text("交换出发与到达")
            }
        }
        CandidateSection(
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
                state.originCandidates.isNotEmpty() &&
                state.destinationCandidates.isNotEmpty(),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("查询")
        }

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
    label: String,
    candidates: List<StationCandidate>,
    placeholder: String,
    enabled: Boolean,
    onAdd: () -> Unit,
    onRemove: (String) -> Unit,
) {
    OutlinedCard(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = label,
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        text = candidateCountText(candidates.size),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (candidates.size >= MAX_CANDIDATE_NAMES) {
                            MaterialTheme.colorScheme.error
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    )
                }
                TextButton(
                    onClick = onAdd,
                    enabled = enabled,
                ) {
                    Text(if (candidates.isEmpty()) "选择" else "管理")
                }
            }
            if (candidates.isEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        text = placeholder,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedButton(
                        onClick = onAdd,
                        enabled = enabled,
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 48.dp),
                    ) {
                        Text(if (label == "出发站") "选择出发站" else "选择目的站")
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
                            enabled = enabled,
                            onRemove = { onRemove(candidate.name) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CandidateChip(
    candidate: StationCandidate,
    candidates: List<StationCandidate>,
    enabled: Boolean,
    onRemove: () -> Unit,
) {
    val note = candidateNote(candidate, candidates)
    Surface(
        modifier = Modifier.widthIn(max = 280.dp),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceVariant,
        contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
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
                        color = MaterialTheme.colorScheme.primary,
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
    OutlinedCard(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onPick)
            .semantics { role = Role.Button }
            .testTag("travel-date-card"),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = "乘车日期",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                text = date.ifBlank { "不填则按今天" },
                style = MaterialTheme.typography.bodyLarge,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (date.isNotBlank() && enabled) {
                    TextButton(onClick = onClear) {
                        Text("清除")
                    }
                }
                Text(
                    text = if (date.isBlank()) "选择" else "修改",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(horizontal = 8.dp),
                )
            }
        }
    }
}

@Composable
private fun SearchParametersCard(
    parameters: SearchParameters,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    OutlinedCard(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onClick)
            .semantics { role = Role.Button }
            .testTag("search-parameters-card"),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = "搜索参数",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "调整",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(horizontal = 8.dp),
                )
            }
            Text(
                text = searchParameterSummary(parameters),
                style = MaterialTheme.typography.bodyLarge,
            )
            Text(
                text = searchParameterDetails(parameters),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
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

package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.HubRecommendationDto
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.SearchOutcomeDto
import com.yizhuan.mobile.data.StationOption
import com.yizhuan.mobile.data.onlineKey
import com.yizhuan.mobile.data.stationFilters
import com.yizhuan.mobile.state.CandidateFilterOption
import com.yizhuan.mobile.state.JourneySort
import com.yizhuan.mobile.state.JourneySortDirection
import com.yizhuan.mobile.state.JourneySortField
import com.yizhuan.mobile.state.LegOnlineUi
import com.yizhuan.mobile.state.OnlineVerificationUi
import com.yizhuan.mobile.state.StationCandidate
import com.yizhuan.mobile.state.candidateDisplayName
import com.yizhuan.mobile.state.candidateFilterKey
import com.yizhuan.mobile.state.candidateFilterOptions
import com.yizhuan.mobile.state.destinationCandidateFilterOptions
import com.yizhuan.mobile.state.filterJourneysByAvailability
import com.yizhuan.mobile.state.filterNotRunningJourneys
import com.yizhuan.mobile.state.filterResultJourneys
import com.yizhuan.mobile.state.journeyAvailabilityStats
import com.yizhuan.mobile.state.journeyLegs
import com.yizhuan.mobile.state.journeySortDirectionText
import com.yizhuan.mobile.state.queryCandidateSummary
import com.yizhuan.mobile.state.searchedCandidateSummary
import com.yizhuan.mobile.state.sortJourneyViews

private val collapsedOnlineSaver = listSaver<Set<String>, String>(
    save = { keys -> keys.toList() },
    restore = { keys -> keys.toSet() },
)

internal fun toggleCollapsedKey(current: Set<String>, key: String): Set<String> =
    if (key in current) current - key else current + key

@Composable
fun SearchResults(
    outcome: SearchOutcomeDto,
    queryFrom: String,
    queryTo: String,
    originCandidates: List<StationCandidate> = emptyList(),
    destinationCandidates: List<StationCandidate> = emptyList(),
    canRelaxTransfer: Boolean,
    onEditDate: () -> Unit,
    onEditStations: () -> Unit,
    onRelaxTransfer: () -> Unit,
    onlineByLeg: Map<String, LegOnlineUi> = emptyMap(),
    onQueryOnline: (JourneyLegDto) -> Unit = {},
    searchGeneration: Int = 0,
    onlineVerification: OnlineVerificationUi = OnlineVerificationUi(),
    onlineConsentEnabled: Boolean = false,
    onVerifyOnline: (List<JourneyLegDto>) -> Unit = {},
    onCancelOnlineVerification: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val resultKey = listOf(
        searchGeneration.toString(),
        outcome.travelDate,
        outcome.views.firstOrNull()?.signature.orEmpty(),
        originCandidates.joinToString("|", transform = ::candidateFilterKey),
        destinationCandidates.joinToString("|", transform = ::candidateFilterKey),
    ).joinToString(":")
    var originCandidateKey by rememberSaveable(resultKey) {
        mutableStateOf<String?>(null)
    }
    var destinationCandidateKey by rememberSaveable(resultKey) {
        mutableStateOf<String?>(null)
    }
    var fromFilter by rememberSaveable(resultKey) {
        mutableStateOf<String?>(null)
    }
    var toFilter by rememberSaveable(resultKey) {
        mutableStateOf<String?>(null)
    }
    var sortFieldName by rememberSaveable(resultKey) {
        mutableStateOf(JourneySortField.Duration.name)
    }
    var sortDirectionName by rememberSaveable(resultKey) {
        mutableStateOf(JourneySortDirection.Asc.name)
    }
    var collapsedOnlineKeys by rememberSaveable(
        resultKey,
        stateSaver = collapsedOnlineSaver,
    ) {
        mutableStateOf(emptySet<String>())
    }
    var showFromDialog by remember { mutableStateOf(false) }
    var showToDialog by remember { mutableStateOf(false) }
    var showSortDialog by remember { mutableStateOf(false) }
    var onlyAvailable by rememberSaveable(resultKey) {
        mutableStateOf(false)
    }

    val originCandidateOptions = remember(outcome.views, originCandidates) {
        candidateFilterOptions(outcome.views, originCandidates)
    }
    val destinationCandidateOptions = remember(outcome.views, destinationCandidates) {
        destinationCandidateFilterOptions(outcome.views, destinationCandidates)
    }
    val selectedOriginCandidate = originCandidates.firstOrNull {
        candidateFilterKey(it) == originCandidateKey
    }
    val selectedDestinationCandidate = destinationCandidates.firstOrNull {
        candidateFilterKey(it) == destinationCandidateKey
    }
    val candidateFiltered = remember(
        outcome.views,
        originCandidateKey,
        destinationCandidateKey,
        originCandidates,
        destinationCandidates,
    ) {
        filterResultJourneys(
            views = outcome.views,
            originCandidate = selectedOriginCandidate,
            destinationCandidate = selectedDestinationCandidate,
            originStation = null,
            destinationStation = null,
        )
    }
    val filters = remember(candidateFiltered) { stationFilters(candidateFiltered) }
    val filtered = remember(candidateFiltered, fromFilter, toFilter) {
        filterResultJourneys(
            views = candidateFiltered,
            originCandidate = null,
            destinationCandidate = null,
            originStation = fromFilter,
            destinationStation = toFilter,
        )
    }
    val runningJourneys = remember(filtered, onlineByLeg) {
        filterNotRunningJourneys(filtered, onlineByLeg)
    }
    val removedNotRunning = filtered.size - runningJourneys.size
    val availabilityStats = remember(runningJourneys, onlineByLeg) {
        journeyAvailabilityStats(runningJourneys, onlineByLeg)
    }
    val availabilityFiltered = remember(runningJourneys, onlyAvailable, onlineByLeg) {
        if (onlyAvailable) {
            filterJourneysByAvailability(runningJourneys, onlineByLeg)
        } else {
            runningJourneys
        }
    }
    val verifyLegs = remember(runningJourneys) {
        runningJourneys
            .flatMap(::journeyLegs)
            .distinctBy(JourneyLegDto::onlineKey)
    }
    val sortField = JourneySortField.fromName(sortFieldName)
    val sortDirection = JourneySortDirection.fromName(sortDirectionName)
    val sorted = remember(
        availabilityFiltered,
        onlineByLeg,
        sortFieldName,
        sortDirectionName,
    ) {
        sortJourneyViews(
            views = availabilityFiltered,
            onlineByLeg = onlineByLeg,
            sort = JourneySort(field = sortField, direction = sortDirection),
        )
    }

    LaunchedEffect(
        filters,
        fromFilter,
        toFilter,
        originCandidateKey,
        destinationCandidateKey,
        originCandidates,
        destinationCandidates,
    ) {
        if (
            originCandidateKey != null &&
            originCandidates.none { candidateFilterKey(it) == originCandidateKey }
        ) {
            originCandidateKey = null
        }
        if (
            destinationCandidateKey != null &&
            destinationCandidates.none {
                candidateFilterKey(it) == destinationCandidateKey
            }
        ) {
            destinationCandidateKey = null
        }
        if (fromFilter != null && filters.origins.none { it.name == fromFilter }) {
            fromFilter = null
        }
        if (toFilter != null && filters.destinations.none { it.name == toFilter }) {
            toFilter = null
        }
    }

    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        ResultHeader(
            outcome = outcome,
            queryFrom = queryFrom,
            queryTo = queryTo,
            originCandidates = originCandidates,
            destinationCandidates = destinationCandidates,
        )
        if (outcome.views.isEmpty()) {
            EmptyResults(
                outcome = outcome,
                originCandidates = originCandidates,
                destinationCandidates = destinationCandidates,
                canRelaxTransfer = canRelaxTransfer,
                onEditDate = onEditDate,
                onEditStations = onEditStations,
                onRelaxTransfer = onRelaxTransfer,
            )
        } else {
            if (runningJourneys.isNotEmpty()) {
                JourneySortBar(
                    field = sortField,
                    direction = sortDirection,
                    onShowFieldDialog = { showSortDialog = true },
                    onToggleDirection = {
                        sortDirectionName = if (sortDirection == JourneySortDirection.Asc) {
                            JourneySortDirection.Desc.name
                        } else {
                            JourneySortDirection.Asc.name
                        }
                    },
                )
            }
            val showCandidateFilters =
                originCandidates.size > 1 || destinationCandidates.size > 1
            val showStationFilters =
                filters.origins.size > 1 || filters.destinations.size > 1
            if (showCandidateFilters || showStationFilters) {
                FilterControls(
                    candidateTotal = outcome.views.size,
                    stationTotal = candidateFiltered.size,
                    visibleTotal = availabilityFiltered.size,
                    showCandidateFilters = showCandidateFilters,
                    showStationFilters = showStationFilters,
                    originCandidateOptions = originCandidateOptions,
                    destinationCandidateOptions = destinationCandidateOptions,
                    originCandidateKey = originCandidateKey,
                    destinationCandidateKey = destinationCandidateKey,
                    origins = filters.origins,
                    destinations = filters.destinations,
                    fromFilter = fromFilter,
                    toFilter = toFilter,
                    hasActiveFilter = originCandidateKey != null ||
                        destinationCandidateKey != null ||
                        fromFilter != null ||
                        toFilter != null ||
                        onlyAvailable,
                    onOriginCandidateSelected = { originCandidateKey = it },
                    onDestinationCandidateSelected = { destinationCandidateKey = it },
                    onFromSelected = { fromFilter = it },
                    onToSelected = { toFilter = it },
                    onShowFromDialog = { showFromDialog = true },
                    onShowToDialog = { showToDialog = true },
                    onClear = {
                        originCandidateKey = null
                        destinationCandidateKey = null
                        fromFilter = null
                        toFilter = null
                        onlyAvailable = false
                    },
                )
            }
            AvailabilityFilterSection(
                stats = availabilityStats,
                removedNotRunning = removedNotRunning,
                onlyAvailable = onlyAvailable,
                onToggleOnlyAvailable = { onlyAvailable = it },
                verification = onlineVerification,
                consentEnabled = onlineConsentEnabled,
                onVerify = { onVerifyOnline(verifyLegs) },
                onCancel = onCancelOnlineVerification,
                onOpenSettings = onOpenSettings,
            )
            if (filtered.isEmpty()) {
                FilterEmptyState()
            } else if (runningJourneys.isEmpty()) {
                NotRunningEmptyState(
                    removedNotRunning = removedNotRunning,
                    onOpenSettings = onOpenSettings,
                )
            } else if (onlyAvailable && availabilityFiltered.isEmpty()) {
                AvailabilityEmptyState(
                    stats = availabilityStats,
                    verification = onlineVerification,
                    consentEnabled = onlineConsentEnabled,
                    onVerify = { onVerifyOnline(verifyLegs) },
                    onCancel = onCancelOnlineVerification,
                    onOpenSettings = onOpenSettings,
                    onToggleOnlyAvailable = { onlyAvailable = it },
                )
            } else {
                sorted.forEach { journey ->
                    JourneyCard(
                        view = journey,
                        onlineByLeg = onlineByLeg,
                        collapsedOnline = collapsedOnlineKeys,
                        onToggleOnlineCollapsed = { key ->
                            collapsedOnlineKeys = toggleCollapsedKey(collapsedOnlineKeys, key)
                        },
                        onQueryOnline = onQueryOnline,
                    )
                }
            }
        }
    }

    if (showFromDialog) {
        StationFilterDialog(
            title = "选择出发站",
            options = filters.origins,
            total = candidateFiltered.size,
            selected = fromFilter,
            onSelect = {
                fromFilter = it
                showFromDialog = false
            },
            onDismiss = { showFromDialog = false },
        )
    }
    if (showToDialog) {
        StationFilterDialog(
            title = "选择到达站",
            options = filters.destinations,
            total = candidateFiltered.size,
            selected = toFilter,
            onSelect = {
                toFilter = it
                showToDialog = false
            },
            onDismiss = { showToDialog = false },
        )
    }
    if (showSortDialog) {
        JourneySortFieldDialog(
            current = sortField,
            onSelect = {
                sortFieldName = it.name
                showSortDialog = false
            },
            onDismiss = { showSortDialog = false },
        )
    }
}

@Composable
private fun ResultHeader(
    outcome: SearchOutcomeDto,
    queryFrom: String,
    queryTo: String,
    originCandidates: List<StationCandidate>,
    destinationCandidates: List<StationCandidate>,
) {
    val count = if (outcome.journeyCount > 0) outcome.journeyCount else outcome.views.size
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = if (count > 0) "$count 个方案" else "查询完成",
                style = MaterialTheme.typography.headlineSmall,
            )
            if (outcome.stats.isNotBlank()) {
                Text(
                    text = outcome.stats,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        val modeLine = listOf(outcome.modeTitle, outcome.travelDate)
            .filter(String::isNotBlank)
            .joinToString(" · ")
        if (modeLine.isNotBlank()) {
            Text(
                text = modeLine,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        val querySummary = queryCandidateSummary(
            originCandidates = originCandidates,
            destinationCandidates = destinationCandidates,
            fallbackOrigin = queryFrom,
            fallbackDestination = queryTo,
        )
        if (querySummary.isNotBlank()) {
            Text(
                text = querySummary,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (outcome.dataAsOf.isNotBlank()) {
            Text(
                text = "数据截至 ${outcome.dataAsOf}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (outcome.truncated) {
            NoticeBanner(
                text = "仅显示前 $count 个方案，筛选只作用于这些方案。",
                warning = true,
            )
        }
        if (outcome.staleNotice.isNotBlank()) {
            NoticeBanner(text = outcome.staleNotice, warning = true)
        }
        if (outcome.networkNotice.isNotBlank()) {
            NoticeBanner(text = outcome.networkNotice, warning = false)
        }
    }
}

@Composable
private fun JourneySortBar(
    field: JourneySortField,
    direction: JourneySortDirection,
    onShowFieldDialog: () -> Unit,
    onToggleDirection: () -> Unit,
) {
    val directionText = journeySortDirectionText(field, direction)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = "排序",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(onClick = onShowFieldDialog) {
                Text("排序：${field.label}")
            }
            OutlinedButton(
                onClick = onToggleDirection,
                modifier = Modifier.semantics {
                    contentDescription = "当前按${field.label}${directionText}排序，点击切换方向"
                },
            ) {
                Text(directionText)
            }
        }
        Text(
            text = buildString {
                append("按${field.label}（$directionText）排序")
                if (field == JourneySortField.Price) {
                    append("，价格未知的方案在后")
                }
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
}

@Composable
private fun JourneySortFieldDialog(
    current: JourneySortField,
    onSelect: (JourneySortField) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("选择排序字段") },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                JourneySortField.entries.forEach { field ->
                    TextButton(
                        onClick = { onSelect(field) },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(if (field == current) "✓ ${field.label}" else field.label)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("关闭")
            }
        },
    )
}

@Composable
private fun FilterControls(
    candidateTotal: Int,
    stationTotal: Int,
    visibleTotal: Int,
    showCandidateFilters: Boolean,
    showStationFilters: Boolean,
    originCandidateOptions: List<CandidateFilterOption>,
    destinationCandidateOptions: List<CandidateFilterOption>,
    originCandidateKey: String?,
    destinationCandidateKey: String?,
    origins: List<StationOption>,
    destinations: List<StationOption>,
    fromFilter: String?,
    toFilter: String?,
    hasActiveFilter: Boolean,
    onOriginCandidateSelected: (String?) -> Unit,
    onDestinationCandidateSelected: (String?) -> Unit,
    onFromSelected: (String?) -> Unit,
    onToSelected: (String?) -> Unit,
    onShowFromDialog: () -> Unit,
    onShowToDialog: () -> Unit,
    onClear: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = "筛选",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            if (hasActiveFilter) {
                TextButton(onClick = onClear) {
                    Text("清除筛选")
                }
            }
        }
        if (showCandidateFilters) {
            Text(
                text = "按候选查看",
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.semantics { heading() },
            )
            CandidateFilterRow(
                label = "出发候选",
                total = candidateTotal,
                options = originCandidateOptions,
                selectedKey = originCandidateKey,
                onSelected = onOriginCandidateSelected,
            )
            CandidateFilterRow(
                label = "到达候选",
                total = candidateTotal,
                options = destinationCandidateOptions,
                selectedKey = destinationCandidateKey,
                onSelected = onDestinationCandidateSelected,
            )
        }
        if (showStationFilters) {
            Text(
                text = "按实际车站筛选",
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.semantics { heading() },
            )
            StationFilterRow(
                label = "出发站",
                total = stationTotal,
                options = origins,
                selected = fromFilter,
                onSelected = onFromSelected,
                onShowMore = onShowFromDialog,
            )
            StationFilterRow(
                label = "到达站",
                total = stationTotal,
                options = destinations,
                selected = toFilter,
                onSelected = onToSelected,
                onShowMore = onShowToDialog,
            )
        }
        if (hasActiveFilter) {
            Text(
                text = "筛选后显示 $visibleTotal / 共 $candidateTotal 个方案",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.semantics {
                    liveRegion = LiveRegionMode.Polite
                },
            )
        }
    }
}

@Composable
private fun CandidateFilterRow(
    label: String,
    total: Int,
    options: List<CandidateFilterOption>,
    selectedKey: String?,
    onSelected: (String?) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            FilterChip(
                selected = selectedKey == null,
                onClick = { onSelected(null) },
                label = { Text("全部 ($total)") },
            )
            options.forEach { option ->
                FilterChip(
                    selected = selectedKey == option.key,
                    onClick = { onSelected(option.key) },
                    label = {
                        Text(
                            "${candidateDisplayName(option.candidate)} · " +
                                "${option.count} 个",
                        )
                    },
                )
            }
        }
    }
}

@Composable
private fun StationFilterRow(
    label: String,
    total: Int,
    options: List<StationOption>,
    selected: String?,
    onSelected: (String?) -> Unit,
    onShowMore: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            FilterChip(
                selected = selected == null,
                onClick = { onSelected(null) },
                label = { Text("全部 ($total)") },
            )
            inlineOptions(options, selected).forEach { option ->
                FilterChip(
                    selected = selected == option.name,
                    onClick = { onSelected(option.name) },
                    label = { Text("${option.name} (${option.count})") },
                )
            }
            if (options.size > INLINE_FILTER_LIMIT) {
                FilterChip(
                    selected = false,
                    onClick = onShowMore,
                    label = { Text("筛选") },
                )
            }
        }
    }
}

@Composable
private fun StationFilterDialog(
    title: String,
    options: List<StationOption>,
    total: Int,
    selected: String?,
    onSelect: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                TextButton(
                    onClick = { onSelect(null) },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(if (selected == null) "✓ 全部 ($total)" else "全部 ($total)")
                }
                options.forEach { option ->
                    TextButton(
                        onClick = { onSelect(option.name) },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            if (selected == option.name) {
                                "✓ ${option.name} (${option.count})"
                            } else {
                                "${option.name} (${option.count})"
                            },
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("关闭")
            }
        },
    )
}

@Composable
private fun FilterEmptyState() {
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = RoundedCornerShape(10.dp),
        modifier = Modifier.semantics {
            liveRegion = LiveRegionMode.Polite
        },
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = "当前筛选下无方案",
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                text = "本次查询仍有其它方案，清除上方筛选后可以继续查看。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
            )
        }
    }
}

@Composable
private fun EmptyResults(
    outcome: SearchOutcomeDto,
    originCandidates: List<StationCandidate>,
    destinationCandidates: List<StationCandidate>,
    canRelaxTransfer: Boolean,
    onEditDate: () -> Unit,
    onEditStations: () -> Unit,
    onRelaxTransfer: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            text = "本次查询无方案",
            style = MaterialTheme.typography.titleMedium,
        )
        if (outcome.text.isNotBlank()) {
            Text(
                text = outcome.text,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (originCandidates.isNotEmpty() || destinationCandidates.isNotEmpty()) {
            Text(
                text = searchedCandidateSummary(
                    originCandidates,
                    destinationCandidates,
                ),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (outcome.hubs.isNotEmpty()) {
            Text(
                text = "可以中转的城市",
                style = MaterialTheme.typography.titleSmall,
            )
            outcome.hubs.forEach { hub ->
                HubCard(hub)
            }
        }
        Text(
            text = "可以尝试：",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedButton(onClick = onEditDate) {
                Text("更换日期")
            }
            OutlinedButton(onClick = onEditStations) {
                Text("增加候选")
            }
            if (canRelaxTransfer) {
                OutlinedButton(onClick = onRelaxTransfer) {
                    Text("放宽换乘")
                }
            }
        }
    }
}

@Composable
private fun HubCard(hub: HubRecommendationDto) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = hub.station,
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "合计 ${hub.totalMinutes} 分钟",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                text = "前一程 ${hub.prevMinutes} 分钟 · ${hub.prevTrains} 班；" +
                    "后一程 ${hub.nextMinutes} 分钟 · ${hub.nextTrains} 班",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun NoticeBanner(
    text: String,
    warning: Boolean,
) {
    Surface(
        color = if (warning) {
            MaterialTheme.colorScheme.errorContainer
        } else {
            MaterialTheme.colorScheme.secondaryContainer
        },
        shape = RoundedCornerShape(10.dp),
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.bodySmall,
            color = if (warning) {
                MaterialTheme.colorScheme.onErrorContainer
            } else {
                MaterialTheme.colorScheme.onSecondaryContainer
            },
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
        )
    }
}

private fun inlineOptions(
    options: List<StationOption>,
    selected: String?,
): List<StationOption> {
    val inline = options.take(INLINE_FILTER_LIMIT)
    if (selected == null || inline.any { it.name == selected }) return inline
    val selectedOption = options.firstOrNull { it.name == selected } ?: return inline
    return inline.dropLast(1) + selectedOption
}

private const val INLINE_FILTER_LIMIT = 4

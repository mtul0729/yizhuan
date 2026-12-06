package com.yizhuan.mobile.ui.search

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.data.stationQuery
import com.yizhuan.mobile.state.MAX_CANDIDATE_NAMES
import com.yizhuan.mobile.state.StationPickerUi
import com.yizhuan.mobile.state.StationTarget

@Composable
fun StationPickerScreen(
    picker: StationPickerUi,
    onBack: () -> Unit,
    onQueryChanged: (String) -> Unit,
    onSuggestionClick: (StationSuggestion) -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: (String) -> Unit,
    onToggleCity: (String) -> Unit,
    onRemoveCandidate: (String) -> Unit,
    onClear: () -> Unit,
    onComplete: () -> Unit,
    onCancelDiscard: () -> Unit = {},
    onConfirmDiscard: () -> Unit = {},
) {
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    var confirmClear by remember { mutableStateOf(false) }

    BackHandler(onBack = onBack)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .imePadding()
            .testTag("station-picker-screen"),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .heightIn(min = 56.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onBack) {
                Text("返回")
            }
            Text(
                text = if (picker.target == StationTarget.To) {
                    "选择目的站"
                } else {
                    "选择出发站"
                },
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier
                    .weight(1f)
                    .padding(horizontal = 8.dp),
            )
            TextButton(
                onClick = { confirmClear = true },
                enabled = picker.draftCandidates.isNotEmpty(),
            ) {
                Text("清空")
            }
        }

        StationSearchField(
            query = picker.query,
            focusRequester = focusRequester,
            onQueryChanged = onQueryChanged,
            onSearch = { focusManager.clearFocus() },
            modifier = Modifier.padding(horizontal = 20.dp),
        )
        Spacer(Modifier.height(8.dp))

        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 20.dp),
        ) {
            if (picker.query.isEmpty()) {
                RecentStations(
                    recent = picker.recent,
                    selected = picker.draftCandidates,
                    onSelect = onStationSelect,
                )
            } else {
                SuggestionList(
                    picker = picker,
                    onSuggestionClick = onSuggestionClick,
                    onStationSelect = onStationSelect,
                    onCitySelect = onCitySelect,
                    onToggleCity = onToggleCity,
                )
            }
        }

        CandidateTray(
            candidates = picker.draftCandidates,
            onRemove = onRemoveCandidate,
            onComplete = onComplete,
        )
    }

    if (picker.discardPrompt) {
        AlertDialog(
            onDismissRequest = onCancelDiscard,
            title = { Text("放弃本次修改？") },
            text = { Text("你还没有点“完成”，本页的候选修改不会保存。") },
            confirmButton = {
                TextButton(onClick = onConfirmDiscard) {
                    Text("放弃修改")
                }
            },
            dismissButton = {
                TextButton(onClick = onCancelDiscard) {
                    Text("继续选择")
                }
            },
        )
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("清空已选车站？") },
            text = { Text("只会清空本次侧的全部候选，不会影响另一侧。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        onClear()
                        confirmClear = false
                    },
                ) {
                    Text("清空")
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmClear = false }) {
                    Text("取消")
                }
            },
        )
    }
}

@Composable
private fun StationSearchField(
    query: String,
    focusRequester: FocusRequester,
    onQueryChanged: (String) -> Unit,
    onSearch: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var value by remember { mutableStateOf(TextFieldValue(query)) }
    LaunchedEffect(Unit) {
        focusRequester.requestFocus()
    }
    LaunchedEffect(query) {
        if (value.text.trim() != query) {
            value = TextFieldValue(query, selection = TextRange(query.length))
        }
    }
    OutlinedTextField(
        value = value,
        onValueChange = { next ->
            value = next
            stationQuery(next.text, next.composition != null)?.let(onQueryChanged)
        },
        singleLine = true,
        placeholder = { Text("输入站名或城市，至少 1 个字") },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { onSearch() }),
        modifier = modifier
            .fillMaxWidth()
            .focusRequester(focusRequester),
    )
}

@Composable
private fun RecentStations(
    recent: List<String>,
    selected: List<String>,
    onSelect: (String) -> Unit,
) {
    if (recent.isEmpty()) {
        Text(
            text = "输入至少 1 个字开始联想，城市可以展开查看下辖车站。",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            text = "最近使用",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            recent.forEach { station ->
                val isSelected = station in selected
                FilterChip(
                    selected = isSelected,
                    enabled = isSelected || selected.size < MAX_CANDIDATE_NAMES,
                    onClick = { onSelect(station) },
                    label = { Text(if (isSelected) "$station · 已加入" else station) },
                )
            }
        }
        if (selected.size >= MAX_CANDIDATE_NAMES) {
            Text(
                text = "每侧最多 $MAX_CANDIDATE_NAMES 个，先移除一个再添加。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}

@Composable
private fun SuggestionList(
    picker: StationPickerUi,
    onSuggestionClick: (StationSuggestion) -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: (String) -> Unit,
    onToggleCity: (String) -> Unit,
) {
    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (picker.suggesting) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Text(
                    text = "正在查找车站…",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        picker.error?.let { error ->
            Text(
                text = error,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
            )
        }
        if (!picker.suggesting && picker.error == null && picker.suggestions.isEmpty()) {
            Text(
                text = "没有找到匹配结果，试试城市名或更短的站名。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            return@Column
        }
        LazyColumn(modifier = Modifier.fillMaxSize()) {
            items(picker.suggestions, key = { "${it.kind}:${it.name}" }) { suggestion ->
                SuggestionRow(
                    suggestion = suggestion,
                    selected = picker.draftCandidates,
                    expanded = suggestion.name in picker.expandedCities,
                    onClick = { onSuggestionClick(suggestion) },
                    onToggleCity = { onToggleCity(suggestion.name) },
                    onStationSelect = onStationSelect,
                    onCitySelect = { onCitySelect(suggestion.name) },
                )
            }
        }
    }
}

@Composable
private fun SuggestionRow(
    suggestion: StationSuggestion,
    selected: List<String>,
    expanded: Boolean,
    onClick: () -> Unit,
    onToggleCity: () -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: () -> Unit,
) {
    val isSelected = suggestion.name in selected
    val atLimit = selected.size >= MAX_CANDIDATE_NAMES
    Column {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .testTag("suggestion-${suggestion.name}")
                .clickable(onClick = if (suggestion.isCity) onToggleCity else onClick)
                .heightIn(min = 48.dp)
                .padding(vertical = 12.dp, horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = suggestion.name,
                    style = MaterialTheme.typography.bodyLarge,
                )
                if (suggestion.isCity) {
                    Text(
                        text = "城市 · 含 ${suggestion.stationCount} 站",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            when {
                suggestion.isCity -> {
                    if (isSelected) {
                        Text(
                            text = "已加入",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    } else {
                        TextButton(
                            onClick = onCitySelect,
                            enabled = !atLimit,
                        ) {
                            Text("加入")
                        }
                    }
                    TextButton(onClick = onToggleCity) {
                        Text(if (expanded) "收起" else "展开")
                    }
                }

                isSelected -> Text(
                    text = "已加入",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
        if (suggestion.isCity && expanded) {
            suggestion.stations.forEach { station ->
                val stationSelected = station in selected
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(enabled = stationSelected || !atLimit) {
                            onStationSelect(station)
                        }
                        .heightIn(min = 48.dp)
                        .padding(start = 20.dp, top = 10.dp, bottom = 10.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = "·",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.width(10.dp))
                    Text(
                        text = station,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f),
                    )
                    when {
                        stationSelected -> Text(
                            text = "已加入",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                        )

                        isSelected -> Text(
                            text = "已包含",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CandidateTray(
    candidates: List<String>,
    onRemove: (String) -> Unit,
    onComplete: () -> Unit,
) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceVariant,
        tonalElevation = 3.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .navigationBarsPadding()
                .padding(horizontal = 20.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .semantics {
                        liveRegion = LiveRegionMode.Polite
                    },
            ) {
                Text(
                    text = "已选 ${candidates.size}/$MAX_CANDIDATE_NAMES",
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = when {
                        candidates.isEmpty() -> "至少选择 1 个"
                        candidates.size >= MAX_CANDIDATE_NAMES -> "已达上限"
                        else -> "还可添加 ${MAX_CANDIDATE_NAMES - candidates.size} 个"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = if (candidates.size >= MAX_CANDIDATE_NAMES) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
            }
            if (candidates.isEmpty()) {
                Text(
                    text = "从上方选择车站或城市，选中后会出现在这里。",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    candidates.forEach { candidate ->
                        DraftCandidateChip(
                            name = candidate,
                            onRemove = { onRemove(candidate) },
                        )
                    }
                }
            }
            if (candidates.size >= MAX_CANDIDATE_NAMES) {
                Text(
                    text = "每侧最多 $MAX_CANDIDATE_NAMES 个，先移除一个再添加。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            Button(
                onClick = onComplete,
                enabled = candidates.isNotEmpty(),
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag("station-picker-complete"),
            ) {
                Text("完成")
            }
        }
    }
}

@Composable
private fun DraftCandidateChip(
    name: String,
    onRemove: () -> Unit,
) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = name,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp),
            )
            IconButton(
                onClick = onRemove,
                modifier = Modifier.semantics {
                    contentDescription = "移除候选$name"
                },
            ) {
                Text("×", style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

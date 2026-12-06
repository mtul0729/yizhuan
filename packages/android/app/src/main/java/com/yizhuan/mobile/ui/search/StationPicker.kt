package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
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
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.StationSuggestion
import com.yizhuan.mobile.data.stationQuery
import com.yizhuan.mobile.state.StationPickerUi
import com.yizhuan.mobile.state.StationTarget

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StationPickerSheet(
    picker: StationPickerUi,
    selectedFrom: String,
    selectedTo: String,
    onDismiss: () -> Unit,
    onQueryChanged: (String) -> Unit,
    onSuggestionClick: (StationSuggestion) -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: (String) -> Unit,
    onToggleCity: (String) -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val selected = if (picker.target == StationTarget.To) selectedTo else selectedFrom

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .navigationBarsPadding()
                .padding(horizontal = 20.dp)
                .padding(bottom = 16.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = if (picker.target == StationTarget.To) {
                        "选择目的站"
                    } else {
                        "选择出发站"
                    },
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onDismiss) {
                    Text("关闭")
                }
            }
            StationSearchField(
                query = picker.query,
                focusRequester = focusRequester,
                onQueryChanged = onQueryChanged,
                onSearch = { focusManager.clearFocus() },
            )
            Spacer(Modifier.height(12.dp))
            if (picker.query.isEmpty()) {
                RecentStations(
                    recent = picker.recent,
                    onSelect = onStationSelect,
                )
            } else {
                SuggestionList(
                    picker = picker,
                    selected = selected,
                    onSuggestionClick = onSuggestionClick,
                    onStationSelect = onStationSelect,
                    onCitySelect = onCitySelect,
                    onToggleCity = onToggleCity,
                )
            }
        }
    }

}

@Composable
private fun StationSearchField(
    query: String,
    focusRequester: FocusRequester,
    onQueryChanged: (String) -> Unit,
    onSearch: () -> Unit,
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
        modifier = Modifier
            .fillMaxWidth()
            .focusRequester(focusRequester),
    )
}

@Composable
private fun RecentStations(
    recent: List<String>,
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
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                FilterChip(
                    selected = false,
                    onClick = { onSelect(station) },
                    label = { Text(station) },
                )
            }
        }
    }
}

@Composable
private fun SuggestionList(
    picker: StationPickerUi,
    selected: String,
    onSuggestionClick: (StationSuggestion) -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: (String) -> Unit,
    onToggleCity: (String) -> Unit,
) {
    when {
        picker.suggesting -> Row(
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

        picker.error != null -> Text(
            text = picker.error,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error,
        )

        picker.suggestions.isEmpty() -> Text(
            text = "没有匹配的车站，换个写法试试。",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        else -> LazyColumn(
            modifier = Modifier.heightIn(max = 360.dp),
        ) {
            items(picker.suggestions, key = { "${it.kind}:${it.name}" }) { suggestion ->
                SuggestionRow(
                    suggestion = suggestion,
                    selected = selected,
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
    selected: String,
    expanded: Boolean,
    onClick: () -> Unit,
    onToggleCity: () -> Unit,
    onStationSelect: (String) -> Unit,
    onCitySelect: () -> Unit,
) {
    Column {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(onClick = if (suggestion.isCity) onToggleCity else onClick)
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
                        text = "含 ${suggestion.stationCount} 站",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            when {
                suggestion.isCity -> {
                    Text(
                        text = "加入候选",
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier
                            .clickable(onClick = onCitySelect)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                    Text(
                        text = if (expanded) "收起" else "展开",
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }

                suggestion.name == selected -> Text(
                    text = "已选",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
        if (suggestion.isCity && expanded) {
            suggestion.stations.forEach { station ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable { onStationSelect(station) }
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
                    if (station == selected) {
                        Text(
                            text = "已选",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                }
            }
        }
    }
}
